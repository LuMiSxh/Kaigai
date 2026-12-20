// Adapted from rust-libp2p, transports/webrtc/src/tokio/udp_mux.rs
// (Copyright 2022 Parity Technologies (UK) Ltd., MIT licence): the idea of a
// UDP mux that reports previously unseen remote addresses instead of dropping
// their packets. Reworked here to share state behind a lock instead of
// request/response channels, and to give every peer its own mux handle because
// all peers share one fixed local ICE ufrag.

//! One UDP socket shared by every WebRTC peer.
//!
//! Packets from a known remote address go to that peer's [`UDPMuxConn`]. A
//! packet from an unknown address is parsed as STUN: when it is a binding
//! request addressed to our ufrag with a valid MESSAGE-INTEGRITY, the mux
//! announces the new peer as [`Incoming`]; anything else is dropped.

use std::{
    collections::{HashMap, HashSet},
    io,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use async_trait::async_trait;
use tokio::{
    net::UdpSocket,
    sync::{OnceCell, mpsc, watch},
    task::JoinHandle,
};
use webrtc::{
    ice::udp_mux::{UDPMux, UDPMuxConn, UDPMuxConnParams, UDPMuxWriter},
    stun::{
        attributes::ATTR_USERNAME,
        integrity::MessageIntegrity,
        message::{BINDING_REQUEST, Message, is_message},
        textattrs::TextAttribute,
    },
    util::{Conn, Error},
};

use crate::session::wait_for_stop;

const RECEIVE_MTU: usize = 8192;
/// Peers announced but not yet picked up by the accept loop.
const ANNOUNCE_QUEUE: usize = 8;
const MAX_REMOTE_UFRAG_LEN: usize = 256;

/// The desktop's fixed ICE credentials.
#[derive(Debug, Clone)]
pub(crate) struct LocalIce {
    pub(crate) ufrag: String,
    pub(crate) pwd: String,
}

/// A remote that sent an authentic ICE binding request from a new address.
pub(crate) struct Incoming {
    pub(crate) addr: SocketAddr,
    pub(crate) remote_ufrag: String,
    /// The UDP network for this peer's ICE agent; call [`PeerMux::release`]
    /// once the peer is finished.
    pub(crate) mux: Arc<PeerMux>,
}

#[derive(Default)]
struct State {
    by_addr: HashMap<SocketAddr, UDPMuxConn>,
    by_ufrag: HashMap<String, UDPMuxConn>,
    /// Remote ufrags announced whose peer has not asked for its connection yet.
    announced: HashSet<String>,
}

struct Shared {
    /// Weak so that the receive task owns the socket: the port is free as
    /// soon as that task ends, whatever the ICE agents still hold.
    socket: Weak<UdpSocket>,
    local_addr: SocketAddr,
    state: Mutex<State>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn conn_for_addr(&self, addr: SocketAddr) -> Option<UDPMuxConn> {
        self.state().by_addr.get(&addr).cloned()
    }

    fn conn_for_ufrag(&self, ufrag: &str) -> Option<UDPMuxConn> {
        self.state().by_ufrag.get(ufrag).cloned()
    }

    /// Marks the ufrag as announced; false when its peer is already known.
    fn announce(&self, ufrag: &str) -> bool {
        let mut state = self.state();
        !state.by_ufrag.contains_key(ufrag) && state.announced.insert(ufrag.to_owned())
    }
}

#[async_trait]
impl UDPMuxWriter for Shared {
    async fn register_conn_for_address(&self, conn: &UDPMuxConn, addr: SocketAddr) {
        let mut state = self.state();
        // A connection that was released while its address was being added
        // must not leave a route behind: it would blackhole that address.
        if !conn.is_closed() && state.by_ufrag.contains_key(conn.key()) {
            state.by_addr.insert(addr, conn.clone());
        }
    }

    async fn send_to(&self, buf: &[u8], target: &SocketAddr) -> Result<usize, Error> {
        let socket = self
            .socket
            .upgrade()
            .ok_or(Error::ErrUseClosedNetworkConn)?;
        Ok(socket.send_to(buf, target).await?)
    }
}

/// Owner of the shared socket; yields each new peer once.
pub(crate) struct UdpMux {
    local_addr: SocketAddr,
    incoming: mpsc::Receiver<Incoming>,
    task: JoinHandle<()>,
}

impl UdpMux {
    /// Binds `addr` and starts receiving until `stop` fires. Must run inside a
    /// tokio runtime context.
    pub(crate) fn bind(
        addr: SocketAddr,
        local: LocalIce,
        stop: watch::Receiver<bool>,
    ) -> io::Result<Self> {
        let socket = std::net::UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        let socket = Arc::new(UdpSocket::from_std(socket)?);
        let local_addr = socket.local_addr()?;
        let shared = Arc::new(Shared {
            socket: Arc::downgrade(&socket),
            local_addr,
            state: Mutex::default(),
        });
        let (announce, incoming) = mpsc::channel(ANNOUNCE_QUEUE);
        let task = tokio::spawn(receive_loop(socket, shared, local, announce, stop));
        Ok(Self {
            local_addr,
            incoming,
            task,
        })
    }

    pub(crate) const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The next new peer; `None` once the mux has stopped.
    pub(crate) async fn next_peer(&mut self) -> Option<Incoming> {
        self.incoming.recv().await
    }

    /// Waits until the receive task has ended and the socket is closed.
    pub(crate) async fn closed(self) {
        let _ = self.task.await;
    }
}

async fn receive_loop(
    socket: Arc<UdpSocket>,
    shared: Arc<Shared>,
    local: LocalIce,
    announce: mpsc::Sender<Incoming>,
    mut stop: watch::Receiver<bool>,
) {
    let mut buffer = vec![0_u8; RECEIVE_MTU];
    loop {
        let received = tokio::select! {
            () = wait_for_stop(&mut stop) => return,
            received = socket.recv_from(&mut buffer) => received,
        };
        match received {
            Ok((len, addr)) => dispatch(&shared, &local, &announce, &buffer[..len], addr).await,
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            Err(error) => {
                tracing::error!(%error, "companion WebRTC socket failed");
                return;
            }
        }
    }
}

async fn dispatch(
    shared: &Arc<Shared>,
    local: &LocalIce,
    announce: &mpsc::Sender<Incoming>,
    packet: &[u8],
    addr: SocketAddr,
) {
    if let Some(conn) = shared.conn_for_addr(addr) {
        forward(&conn, packet, addr).await;
        return;
    }
    let Some(remote_ufrag) = authentic_remote_ufrag(packet, local) else {
        return;
    };
    // The same browser reaching us from another address.
    if let Some(conn) = shared.conn_for_ufrag(&remote_ufrag) {
        conn.add_address(addr).await;
        forward(&conn, packet, addr).await;
        return;
    }
    if !shared.announce(&remote_ufrag) {
        return;
    }
    let mux = Arc::new(PeerMux {
        shared: Arc::clone(shared),
        addr,
        remote_ufrag: remote_ufrag.clone(),
        first_packet: Mutex::new(Some(packet.to_vec())),
        conn: OnceCell::new(),
    });
    let incoming = Incoming {
        addr,
        remote_ufrag,
        mux,
    };
    if let Err(rejected) = announce.try_send(incoming) {
        tracing::debug!(%addr, "companion WebRTC accept queue is full");
        rejected.into_inner().mux.release();
    }
}

async fn forward(conn: &UDPMuxConn, packet: &[u8], addr: SocketAddr) {
    if let Err(error) = conn.write_packet(packet, addr).await {
        tracing::debug!(%addr, %error, "cannot hand packet to WebRTC peer");
    }
}

/// The remote's ufrag when `packet` is a STUN binding request for our ufrag
/// whose MESSAGE-INTEGRITY verifies with our password.
fn authentic_remote_ufrag(packet: &[u8], local: &LocalIce) -> Option<String> {
    if !is_message(packet) {
        return None;
    }
    let mut message = Message::new();
    message.unmarshal_binary(packet).ok()?;
    if message.typ != BINDING_REQUEST {
        return None;
    }
    let username = TextAttribute::get_from_as(&message, ATTR_USERNAME)
        .ok()?
        .text;
    let (ours, remote) = username.split_once(':')?;
    if ours != local.ufrag || remote.is_empty() || remote.len() > MAX_REMOTE_UFRAG_LEN {
        return None;
    }
    MessageIntegrity::new_short_term_integrity(local.pwd.clone())
        .check(&mut message)
        .ok()?;
    Some(remote.to_owned())
}

/// The UDP network of one peer's ICE agent.
pub(crate) struct PeerMux {
    shared: Arc<Shared>,
    addr: SocketAddr,
    remote_ufrag: String,
    first_packet: Mutex<Option<Vec<u8>>>,
    conn: OnceCell<UDPMuxConn>,
}

impl PeerMux {
    async fn create_conn(&self) -> UDPMuxConn {
        let writer: Arc<dyn UDPMuxWriter + Send + Sync> = self.shared.clone();
        let conn = UDPMuxConn::new(UDPMuxConnParams {
            local_addr: self.shared.local_addr,
            key: self.remote_ufrag.clone(),
            udp_mux: Arc::downgrade(&writer),
        });
        {
            let mut state = self.shared.state();
            state.announced.remove(&self.remote_ufrag);
            state
                .by_ufrag
                .insert(self.remote_ufrag.clone(), conn.clone());
        }
        conn.add_address(self.addr).await;
        let first = self
            .first_packet
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(packet) = first {
            forward(&conn, &packet, self.addr).await;
        }
        conn
    }

    /// Forgets the peer and closes its connection; safe to call repeatedly.
    pub(crate) fn release(&self) {
        let mut state = self.shared.state();
        state.announced.remove(&self.remote_ufrag);
        if let Some(conn) = state.by_ufrag.remove(&self.remote_ufrag) {
            for addr in conn.get_addresses() {
                state.by_addr.remove(&addr);
            }
            // Closed under the lock so that register_conn_for_address sees it.
            conn.close();
        }
    }
}

#[async_trait]
impl UDPMux for PeerMux {
    async fn close(&self) -> Result<(), Error> {
        self.release();
        Ok(())
    }

    /// Every peer has exactly one connection, whatever ufrag the agent asks for.
    async fn get_conn(self: Arc<Self>, _ufrag: &str) -> Result<Arc<dyn Conn + Send + Sync>, Error> {
        let conn = self.conn.get_or_init(|| self.create_conn()).await.clone();
        Ok(Arc::new(conn))
    }

    async fn remove_conn_by_ufrag(&self, _ufrag: &str) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rtc::tests::binding_request;

    const UFRAG: &str = "localUfrag0123456";
    const PWD: &str = "localPassword0123456789abcdefghi";

    fn local() -> LocalIce {
        LocalIce {
            ufrag: UFRAG.into(),
            pwd: PWD.into(),
        }
    }

    #[test]
    fn only_a_request_for_our_ufrag_signed_with_our_password_is_authentic() {
        let authentic = binding_request(UFRAG, "remote", PWD);
        assert_eq!(
            authentic_remote_ufrag(&authentic, &local()).as_deref(),
            Some("remote")
        );

        let rejected = [
            (
                "unknown local ufrag",
                binding_request("other", "remote", PWD),
            ),
            (
                "wrong password",
                binding_request(UFRAG, "remote", "wrongPassword0123456789abcdefghi"),
            ),
            ("empty remote ufrag", binding_request(UFRAG, "", PWD)),
            (
                "oversized remote ufrag",
                binding_request(UFRAG, &"r".repeat(MAX_REMOTE_UFRAG_LEN + 1), PWD),
            ),
            ("not stun", b"hello, definitely not stun".to_vec()),
            ("truncated stun", authentic[..authentic.len() - 3].to_vec()),
        ];
        for (name, packet) in rejected {
            assert_eq!(authentic_remote_ufrag(&packet, &local()), None, "{name}");
        }
    }

    #[tokio::test]
    async fn registering_an_address_after_release_leaves_no_route() {
        let (_stop, stop_rx) = watch::channel(false);
        let mut mux = UdpMux::bind(([127, 0, 0, 1], 0).into(), local(), stop_rx).unwrap();
        let client = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .send_to(&binding_request(UFRAG, "remote", PWD), mux.local_addr())
            .unwrap();
        let incoming = mux.next_peer().await.unwrap();
        // Creates the connection the peer's ICE agent would ask for.
        Arc::clone(&incoming.mux).get_conn("").await.unwrap();
        let conn = incoming.mux.conn.get().unwrap().clone();

        incoming.mux.release();
        let late: SocketAddr = "127.0.0.1:9".parse().unwrap();
        incoming
            .mux
            .shared
            .register_conn_for_address(&conn, late)
            .await;

        assert!(incoming.mux.shared.conn_for_addr(late).is_none());
        assert!(incoming.mux.shared.state().by_addr.is_empty());
    }
}

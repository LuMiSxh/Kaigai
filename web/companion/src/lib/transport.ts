/** Why a transport ended on its own. 'unauthorized' must not be retried with the same credentials. */
export type CloseReason = 'unauthorized' | 'lost';

export interface TransportEvents {
	/** The link is usable: for WebRTC, the auth handshake has been accepted. */
	opened(): void;
	message(text: string): void;
	/** Fires at most once, and never after `Transport.close()`. */
	closed(reason: CloseReason): void;
}

export interface Transport {
	/** False when the link is not open, so nothing was sent. */
	send(text: string): boolean;
	/** Silent teardown: no `closed` event follows. */
	close(): void;
}

/** Close code the desktop's WebSocket server uses for a rejected token. */
const WS_UNAUTHORIZED = 4401;

/** Direct WebSocket to the desktop that served this page (LAN HTTP, or the dev proxy). */
export function openWebSocket(token: string, events: TransportEvents): Transport {
	const url = new URL('ws', document.baseURI);
	url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
	url.searchParams.set('token', token);
	const socket = new WebSocket(url);
	let silenced = false;

	socket.onopen = () => events.opened();
	socket.onmessage = (event) => events.message(event.data as string);
	socket.onclose = (event) => {
		if (!silenced) events.closed(event.code === WS_UNAUTHORIZED ? 'unauthorized' : 'lost');
	};

	return {
		send(text) {
			if (socket.readyState !== WebSocket.OPEN) return false;
			socket.send(text);
			return true;
		},
		close() {
			silenced = true;
			socket.close();
		}
	};
}

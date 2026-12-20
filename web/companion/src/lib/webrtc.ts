import type { Pairing } from './pairing.ts';
import type { CloseReason, Transport, TransportEvents } from './transport.ts';

const HANDSHAKE_TIMEOUT_MS = 10_000;
const HOST_PRIORITY = 2_130_706_431;

/** The mid of the offer's application m-line, which the answer's BUNDLE group must name. */
function applicationMid(offerSdp: string): string {
	const lines = offerSdp.split(/\r?\n/);
	const start = lines.findIndex((line) => line.startsWith('m=application'));
	if (start === -1) throw new Error('offer has no application m-line');
	for (const line of lines.slice(start + 1)) {
		if (line.startsWith('m=')) break;
		if (line.startsWith('a=mid:')) return line.slice('a=mid:'.length).trim();
	}
	throw new Error('application m-line has no mid');
}

/** Synthesizes the desktop's SDP answer from the pairing, so no signaling channel is needed. */
export function answerSdp(offerSdp: string, pairing: Pairing): string {
	const mid = applicationMid(offerSdp);
	const addresses = pairing.hostname ? [...pairing.hosts, pairing.hostname] : pairing.hosts;
	return (
		[
			'v=0',
			'o=- 0 0 IN IP4 0.0.0.0',
			's=-',
			't=0 0',
			`a=group:BUNDLE ${mid}`,
			'a=ice-lite',
			`m=application ${pairing.port} UDP/DTLS/SCTP webrtc-datachannel`,
			`c=IN IP4 ${pairing.hosts[0] ?? '0.0.0.0'}`,
			`a=mid:${mid}`,
			`a=ice-ufrag:${pairing.iceUfrag}`,
			`a=ice-pwd:${pairing.icePwd}`,
			`a=fingerprint:sha-256 ${pairing.fingerprint}`,
			'a=setup:passive',
			'a=sctp-port:5000',
			'a=max-message-size:16384',
			...addresses.map(
				(host, i) => `a=candidate:${i} 1 UDP ${HOST_PRIORITY - i} ${host} ${pairing.port} typ host`
			),
			'a=end-of-candidates'
		].join('\r\n') + '\r\n'
	);
}

/** Hex HMAC-SHA256 of the desktop's challenge nonce, keyed with the pairing token. */
export async function authMac(token: string, nonce: string): Promise<string> {
	const encoder = new TextEncoder();
	const key = await crypto.subtle.importKey('raw', encoder.encode(token), { name: 'HMAC', hash: 'SHA-256' }, false, [
		'sign'
	]);
	const mac = await crypto.subtle.sign('HMAC', key, encoder.encode(nonce));
	return Array.from(new Uint8Array(mac), (byte) => byte.toString(16).padStart(2, '0')).join('');
}

function messageField(text: string, name: 'type' | 'nonce'): string | null {
	try {
		const value = (JSON.parse(text) as Record<string, unknown> | null)?.[name];
		return typeof value === 'string' ? value : null;
	} catch {
		return null;
	}
}

const ALNUM = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789';

/** Random 32-char ICE credential; the desktop learns it from the STUN USERNAME and uses it as ufrag and pwd. */
function iceCredential(): string {
	const bytes = crypto.getRandomValues(new Uint8Array(32));
	return Array.from(bytes, (byte) => ALNUM[byte % ALNUM.length]).join('');
}

/** Replaces the offer's ICE ufrag and pwd with `credential` (webrtc-rs signs its own checks with the remote pwd). */
export function withIceCredential(offerSdp: string, credential: string): string {
	return offerSdp
		.replace(/^a=ice-ufrag:.*$/gm, `a=ice-ufrag:${credential}`)
		.replace(/^a=ice-pwd:.*$/gm, `a=ice-pwd:${credential}`);
}

/** Direct DataChannel to the desktop, authenticated by challenge/response before it counts as open. */
export function openWebRtc(pairing: Pairing, events: TransportEvents): Transport {
	const pc = new RTCPeerConnection({ iceServers: [] });
	const channel = pc.createDataChannel('kaigai', { ordered: true });
	let phase: 'challenge' | 'verdict' | 'open' | 'ended' = 'challenge';

	const teardown = () => {
		phase = 'ended';
		clearTimeout(timeout);
		channel.close();
		pc.close();
	};
	const end = (reason: CloseReason) => {
		if (phase === 'ended') return;
		teardown();
		events.closed(reason);
	};
	const timeout = setTimeout(() => end('lost'), HANDSHAKE_TIMEOUT_MS);

	const answerChallenge = (nonce: string) => {
		phase = 'verdict';
		authMac(pairing.token, nonce).then(
			(mac) => {
				if (phase === 'verdict') channel.send(JSON.stringify({ type: 'auth', mac }));
			},
			() => end('lost')
		);
	};

	channel.onmessage = (event) => {
		const text = event.data as string;
		if (phase === 'open') return events.message(text);
		if (phase === 'ended') return;
		const type = messageField(text, 'type');
		if (type === 'unauthorized') return end('unauthorized');
		if (phase === 'challenge') {
			const nonce = messageField(text, 'nonce');
			if (type === 'challenge' && nonce) answerChallenge(nonce);
			else end('lost');
			return;
		}
		phase = 'open';
		clearTimeout(timeout);
		events.opened();
		events.message(text);
	};
	channel.onclose = () => end('lost');
	pc.onconnectionstatechange = () => {
		if (pc.connectionState === 'failed' || pc.connectionState === 'closed') end('lost');
	};

	const connect = async () => {
		const created = await pc.createOffer();
		const sdp = withIceCredential(created.sdp ?? '', iceCredential());
		await pc.setLocalDescription({ type: 'offer', sdp });
		await pc.setRemoteDescription({ type: 'answer', sdp: answerSdp(sdp, pairing) });
	};
	connect().catch((error) => {
		console.warn('webrtc setup failed', error);
		end('lost');
	});

	return {
		send(text) {
			if (phase !== 'open' || channel.readyState !== 'open') return false;
			channel.send(text);
			return true;
		},
		close() {
			if (phase !== 'ended') teardown();
		}
	};
}

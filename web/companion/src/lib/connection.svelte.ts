import {
	PROTOCOL_VERSION,
	type Appearance,
	type ClientMessage,
	type Cue,
	type ServerMessage,
	type SessionStatus
} from './protocol';
import { cuesAtSessionStart, insertCues } from './cues.ts';
import { consumeLinkHash, forgetPairing, loadPairing, loadToken, saveToken, type Pairing } from './pairing.ts';
import { openWebSocket, type CloseReason, type Transport, type TransportEvents } from './transport.ts';
import { openWebRtc } from './webrtc.ts';

// VOD sync looks cues up by media time, so keep a whole stream's worth.
const MAX_HISTORY = 20_000;
const RETRY_MIN_MS = 500;
const RETRY_MAX_MS = 8000;

/** How this page reaches the desktop; 'none' means there is nothing to connect with yet. */
export type Route = 'webrtc' | 'websocket' | 'none';

export type LinkState = 'connecting' | 'online' | 'offline' | 'unauthorized';

export interface ArrivedCue extends Cue {
	/** `performance.now()` when the cue reached this device. */
	arrivedAt: number;
}

const DEFAULT_APPEARANCE: Appearance = {
	fontSizePx: 28,
	fontWeight: 600,
	textColor: '#ffffff',
	backgroundColor: '#000000',
	backgroundOpacity: 0.55
};

/** GitHub Pages cannot reach the desktop's plain ws:// server from HTTPS, so it only pairs over WebRTC. */
const onGithubPages = () => location.hostname.endsWith('.github.io');

/** Live link to the desktop app's companion server. */
export class Connection {
	link = $state<LinkState>('connecting');
	status = $state<SessionStatus>('idle');
	streamUrl = $state<string | null>(null);
	desktopVersion = $state('');
	appearance = $state<Appearance>(DEFAULT_APPEARANCE);
	cues = $state<ArrivedCue[]>([]);
	partial = $state<{ stable: string; unstable: string } | null>(null);
	/** False after the desktop cleared the on-screen caption (silence). */
	captionVisible = $state(true);
	error = $state<string | null>(null);
	/** Media time the current session began transcribing at. */
	startMs = $state(0);
	/** Whether the desktop can restart transcription at an offset. */
	canSeek = $state(false);
	processedMs = $state(0);
	latencyMs = $state(0);

	route = $state<Route>('none');
	pairing = $state.raw<Pairing | null>(null);
	/** Why the last scanned pairing link was rejected. */
	pairNotice = $state<string | null>(null);

	#transport: Transport | null = null;
	#retryMs = RETRY_MIN_MS;
	#retryTimer: ReturnType<typeof setTimeout> | undefined;
	#token = '';
	#closed = false;

	start() {
		this.pairNotice = consumeLinkHash();
		this.#select();
		this.#closed = false;
		this.#open();
		document.addEventListener('visibilitychange', this.#onVisible);
	}

	stop() {
		this.#closed = true;
		clearTimeout(this.#retryTimer);
		document.removeEventListener('visibilitychange', this.#onVisible);
		this.#transport?.close();
	}

	send(message: ClientMessage) {
		if (this.#transport?.send(JSON.stringify(message))) this.error = null;
	}

	/** Restarts transcription of the current video at `fromMs`, keeping the cues already received. */
	seek(fromMs: number) {
		if (this.canSeek && this.streamUrl) this.send({ type: 'seek', url: this.streamUrl, fromMs });
	}

	/** Manual pairing code for the WebSocket route. */
	setToken(token: string) {
		this.#token = token.trim();
		saveToken(this.#token);
		this.reconnect();
	}

	forgetPairing() {
		forgetPairing();
		this.reconnect();
	}

	reconnect() {
		clearTimeout(this.#retryTimer);
		this.#retryMs = RETRY_MIN_MS;
		this.#transport?.close();
		this.#select();
		this.#open();
	}

	#select() {
		this.pairing = loadPairing();
		this.#token = loadToken();
		this.route = this.pairing ? 'webrtc' : onGithubPages() ? 'none' : 'websocket';
	}

	// iOS suspends background tabs and silently kills their sockets.
	#onVisible = () => {
		if (document.visibilityState === 'visible' && this.link !== 'online' && this.link !== 'unauthorized') this.reconnect();
	};

	#open() {
		const { route, pairing } = this;
		if (route === 'none' || (route === 'websocket' && !this.#token)) {
			this.link = 'unauthorized';
			return;
		}
		this.link = 'connecting';
		const events: TransportEvents = {
			opened: () => {
				this.#retryMs = RETRY_MIN_MS;
			},
			message: (text) => {
				try {
					this.#handle(JSON.parse(text) as ServerMessage);
				} catch (error) {
					console.warn('bad companion message', error);
				}
			},
			closed: (reason) => this.#onClosed(reason)
		};
		this.#transport = route === 'webrtc' && pairing ? openWebRtc(pairing, events) : openWebSocket(this.#token, events);
	}

	#onClosed(reason: CloseReason) {
		this.#transport = null;
		// Retrying with rejected credentials is pointless.
		if (reason === 'unauthorized') {
			this.link = 'unauthorized';
			return;
		}
		this.link = 'offline';
		if (this.#closed) return;
		this.#retryTimer = setTimeout(() => this.#open(), this.#retryMs);
		this.#retryMs = Math.min(this.#retryMs * 2, RETRY_MAX_MS);
	}

	#append(added: ArrivedCue[]) {
		this.cues = insertCues(this.cues, added, MAX_HISTORY);
	}

	#setStart(startMs: number | undefined) {
		this.canSeek = startMs !== undefined;
		this.startMs = startMs ?? 0;
	}

	#handle(message: ServerMessage) {
		const now = performance.now();
		switch (message.type) {
			case 'hello':
				if (message.protocol !== PROTOCOL_VERSION) {
					this.error = `Desktop app speaks protocol ${message.protocol}, this page ${PROTOCOL_VERSION}. Update Kaigai or reload.`;
				}
				this.link = 'online';
				this.desktopVersion = message.version;
				this.status = message.status;
				this.streamUrl = message.streamUrl;
				this.#setStart(message.startMs);
				this.appearance = message.appearance;
				this.cues = message.history.map((cue) => ({ ...cue, arrivedAt: now }));
				this.partial = null;
				break;
			case 'history':
				this.#append(message.cues.map((cue) => ({ ...cue, arrivedAt: now })));
				break;
			case 'status':
				this.status = message.status;
				if (message.status === 'starting') {
					this.cues = cuesAtSessionStart(this.cues, message.streamUrl === this.streamUrl, message.startMs ?? 0);
					this.partial = null;
					this.processedMs = message.startMs ?? 0;
				}
				this.streamUrl = message.streamUrl;
				this.#setStart(message.startMs);
				break;
			case 'subtitle': {
				const { startMs, endMs, text } = message;
				this.#append([{ startMs, endMs, text, arrivedAt: now }]);
				this.partial = null;
				this.captionVisible = true;
				break;
			}
			case 'partial':
				this.partial = { stable: message.stable, unstable: message.unstable };
				this.captionVisible = true;
				break;
			case 'clear':
				this.partial = null;
				this.captionVisible = false;
				break;
			case 'error':
				this.error = message.message;
				break;
			case 'progress':
				this.processedMs = message.processedMs;
				this.latencyMs = message.latencyMs;
				break;
			case 'appearance':
				this.appearance = message.appearance;
				break;
		}
	}
}

import {
	PROTOCOL_VERSION,
	type Appearance,
	type ClientMessage,
	type Cue,
	type ServerMessage,
	type SessionStatus
} from './protocol';

const TOKEN_KEY = 'kaigai.token';
// VOD sync looks cues up by media time, so keep a whole stream's worth.
const MAX_HISTORY = 20_000;
const RETRY_MIN_MS = 500;
const RETRY_MAX_MS = 8000;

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

/** Pairing token: taken from `#token=` (QR link) once, then remembered. */
function resolveToken(): string {
	const hash = new URLSearchParams(location.hash.slice(1));
	const fromLink = hash.get('token');
	if (fromLink) {
		localStorage.setItem(TOKEN_KEY, fromLink);
		history.replaceState(null, '', location.pathname + location.search);
		return fromLink;
	}
	return localStorage.getItem(TOKEN_KEY) ?? '';
}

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
	processedMs = $state(0);
	latencyMs = $state(0);

	#socket: WebSocket | null = null;
	#retryMs = RETRY_MIN_MS;
	#retryTimer: ReturnType<typeof setTimeout> | undefined;
	#token = '';
	#closed = false;

	start() {
		this.#token = resolveToken();
		this.#closed = false;
		this.#open();
		document.addEventListener('visibilitychange', this.#onVisible);
	}

	stop() {
		this.#closed = true;
		clearTimeout(this.#retryTimer);
		document.removeEventListener('visibilitychange', this.#onVisible);
		this.#socket?.close();
	}

	send(message: ClientMessage) {
		if (this.#socket?.readyState === WebSocket.OPEN) {
			this.error = null;
			this.#socket.send(JSON.stringify(message));
		}
	}

	setToken(token: string) {
		this.#token = token.trim();
		localStorage.setItem(TOKEN_KEY, this.#token);
		this.reconnect();
	}

	reconnect() {
		clearTimeout(this.#retryTimer);
		this.#retryMs = RETRY_MIN_MS;
		this.#socket?.close();
		this.#open();
	}

	// iOS suspends background tabs and silently kills their sockets.
	#onVisible = () => {
		if (document.visibilityState === 'visible' && this.link !== 'online') this.reconnect();
	};

	#open() {
		const url = new URL('ws', document.baseURI);
		url.protocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
		url.searchParams.set('token', this.#token);
		this.link = 'connecting';
		const socket = new WebSocket(url);
		this.#socket = socket;

		socket.onopen = () => {
			this.#retryMs = RETRY_MIN_MS;
		};
		socket.onmessage = (event) => {
			try {
				this.#handle(JSON.parse(event.data as string) as ServerMessage);
			} catch (error) {
				console.warn('bad companion message', error);
			}
		};
		socket.onclose = (event) => {
			if (this.#socket !== socket) return;
			this.#socket = null;
			// 4401: token rejected — retrying with the same token is pointless.
			if (event.code === 4401) {
				this.link = 'unauthorized';
				return;
			}
			this.link = 'offline';
			if (this.#closed) return;
			this.#retryTimer = setTimeout(() => this.#open(), this.#retryMs);
			this.#retryMs = Math.min(this.#retryMs * 2, RETRY_MAX_MS);
		};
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
				this.appearance = message.appearance;
				this.cues = message.history.map((cue) => ({ ...cue, arrivedAt: now }));
				this.partial = null;
				break;
			case 'status':
				this.status = message.status;
				this.streamUrl = message.streamUrl;
				if (message.status === 'starting') {
					this.cues = [];
					this.partial = null;
					this.processedMs = 0;
				}
				break;
			case 'subtitle': {
				const { startMs, endMs, text } = message;
				const next = [...this.cues, { startMs, endMs, text, arrivedAt: now }];
				this.cues = next.length > MAX_HISTORY ? next.slice(-MAX_HISTORY) : next;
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

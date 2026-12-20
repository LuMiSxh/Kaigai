const PAIRING_KEY = 'kaigai.pairing';
const TOKEN_KEY = 'kaigai.token';

/** Desktop identity and credentials from the QR code (`#pair=`), see the companion WebRTC spec. */
export interface Pairing {
	/** LAN IPv4 addresses of the desktop. */
	hosts: string[];
	/** mDNS hostname, offered as one more candidate. */
	hostname?: string;
	port: number;
	/** DTLS certificate fingerprint, uppercase hex with colons. */
	fingerprint: string;
	iceUfrag: string;
	icePwd: string;
	token: string;
}

export class PairingError extends Error {
	override name = 'PairingError';
}

const IPV4 = /^(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)$/;
// Values are interpolated into SDP lines, so keep them to a strict alphabet.
const HOSTNAME = /^[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?$/;
const FINGERPRINT = /^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/;
const UFRAG = /^[A-Za-z0-9]{16}$/;
const PWD = /^[A-Za-z0-9]{32}$/;
const TOKEN = /^[0-9a-fA-F]{64}$/;

function field<T>(value: unknown, test: (v: unknown) => v is T, name: string): T {
	if (!test(value)) throw new PairingError(`The pairing code is invalid (${name}). Scan a fresh QR code.`);
	return value;
}

const matches = (pattern: RegExp) => (v: unknown): v is string => typeof v === 'string' && pattern.test(v);

/** Decodes and validates the base64url JSON from a `#pair=` link. */
export function parsePairing(encoded: string): Pairing {
	let raw: unknown;
	try {
		const base64 = encoded.replace(/-/g, '+').replace(/_/g, '/');
		const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
		raw = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
	} catch {
		throw new PairingError('The pairing code is damaged. Scan a fresh QR code.');
	}
	if (typeof raw !== 'object' || raw === null) throw new PairingError('The pairing code is invalid. Scan a fresh QR code.');
	const p = raw as Record<string, unknown>;
	if (p.v !== 1) throw new PairingError('This pairing code is from a different Kaigai version. Update Kaigai and scan again.');

	const hosts = field(p.h, (v): v is string[] => Array.isArray(v) && v.every(matches(IPV4)), 'hosts');
	const hostname = p.n === undefined ? undefined : field(p.n, matches(HOSTNAME), 'hostname');
	const port = field(p.p, (v): v is number => Number.isInteger(v) && (v as number) >= 1 && (v as number) <= 65535, 'port');
	return {
		hosts,
		...(hostname === undefined ? {} : { hostname }),
		port,
		fingerprint: field(p.f, matches(FINGERPRINT), 'fingerprint'),
		iceUfrag: field(p.u, matches(UFRAG), 'ufrag'),
		icePwd: field(p.w, matches(PWD), 'password'),
		token: field(p.k, matches(TOKEN), 'token')
	};
}

/**
 * Takes `#pair=` / `#token=` credentials from the page URL into storage and strips the hash.
 * Returns a user-facing message when the pairing payload was rejected.
 */
export function consumeLinkHash(): string | null {
	const hash = new URLSearchParams(location.hash.slice(1));
	const pair = hash.get('pair');
	const token = hash.get('token');
	if (!pair && !token) return null;
	history.replaceState(null, '', location.pathname + location.search);
	if (token) localStorage.setItem(TOKEN_KEY, token);
	if (!pair) return null;
	try {
		parsePairing(pair);
	} catch (error) {
		if (error instanceof PairingError) return error.message;
		throw error;
	}
	localStorage.setItem(PAIRING_KEY, pair);
	return null;
}

export function loadPairing(): Pairing | null {
	const stored = localStorage.getItem(PAIRING_KEY);
	if (!stored) return null;
	try {
		return parsePairing(stored);
	} catch {
		localStorage.removeItem(PAIRING_KEY);
		return null;
	}
}

export function forgetPairing() {
	localStorage.removeItem(PAIRING_KEY);
}

export function loadToken(): string {
	return localStorage.getItem(TOKEN_KEY) ?? '';
}

export function saveToken(token: string) {
	localStorage.setItem(TOKEN_KEY, token);
}

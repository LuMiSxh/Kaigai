import { describe, expect, it } from 'vitest';
import { PairingError, parsePairing, type Pairing } from './pairing.ts';
import { answerSdp, authMac, withIceCredential } from './webrtc.ts';

const TOKEN = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef';
const FINGERPRINT = Array.from({ length: 32 }, (_, i) => (i * 7 + 10).toString(16).toUpperCase().padStart(2, '0')).join(':');

const pairing: Pairing = {
	hosts: ['192.168.1.5', '10.0.0.7'],
	port: 7318,
	fingerprint: FINGERPRINT,
	iceUfrag: 'abcdEFGH01234567',
	icePwd: 'abcdefghijklmnopqrstuvwxyz012345',
	token: TOKEN
};

const encode = (payload: unknown) =>
	btoa(JSON.stringify(payload)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

const wire = {
	v: 1,
	h: ['192.168.1.5', '10.0.0.7'],
	p: 7318,
	f: FINGERPRINT,
	u: 'abcdEFGH01234567',
	w: 'abcdefghijklmnopqrstuvwxyz012345',
	k: TOKEN
};

const offer = (mid: string) =>
	['v=0', 'o=- 4611 2 IN IP4 127.0.0.1', 's=-', 't=0 0', `a=group:BUNDLE ${mid}`, 'm=application 9 UDP/DTLS/SCTP webrtc-datachannel', 'c=IN IP4 0.0.0.0', `a=mid:${mid}`, 'a=sctp-port:5000', ''].join('\r\n');

describe('answerSdp', () => {
	it('synthesizes the desktop answer with one candidate per host', () => {
		expect(answerSdp(offer('0'), pairing)).toBe(
			[
				'v=0',
				'o=- 0 0 IN IP4 0.0.0.0',
				's=-',
				't=0 0',
				'a=group:BUNDLE 0',
				'a=ice-lite',
				'm=application 7318 UDP/DTLS/SCTP webrtc-datachannel',
				'c=IN IP4 192.168.1.5',
				'a=mid:0',
				'a=ice-ufrag:abcdEFGH01234567',
				'a=ice-pwd:abcdefghijklmnopqrstuvwxyz012345',
				`a=fingerprint:sha-256 ${FINGERPRINT}`,
				'a=setup:passive',
				'a=sctp-port:5000',
				'a=max-message-size:16384',
				'a=candidate:0 1 UDP 2130706431 192.168.1.5 7318 typ host',
				'a=candidate:1 1 UDP 2130706430 10.0.0.7 7318 typ host',
				'a=end-of-candidates',
				''
			].join('\r\n')
		);
	});

	it('adds the mDNS hostname as a candidate and takes the mid from the offer', () => {
		const sdp = answerSdp(offer('data'), { ...pairing, hosts: ['192.168.1.5'], hostname: 'Lucas-MacBook.local' });
		expect(sdp).toContain('a=group:BUNDLE data\r\n');
		expect(sdp).toContain('a=mid:data\r\n');
		expect(sdp).toContain(
			'a=candidate:0 1 UDP 2130706431 192.168.1.5 7318 typ host\r\na=candidate:1 1 UDP 2130706430 Lucas-MacBook.local 7318 typ host\r\na=end-of-candidates\r\n'
		);
	});

	it('falls back to 0.0.0.0 without hosts', () => {
		const sdp = answerSdp(offer('0'), { ...pairing, hosts: [], hostname: 'mac.local' });
		expect(sdp).toContain('c=IN IP4 0.0.0.0\r\n');
		expect(sdp).toContain('a=candidate:0 1 UDP 2130706431 mac.local 7318 typ host\r\n');
	});

	it('rejects an offer without an application m-line', () => {
		expect(() => answerSdp('v=0\r\nm=audio 9 RTP/AVP 0\r\na=mid:0\r\n', pairing)).toThrow('application m-line');
	});
});

describe('withIceCredential', () => {
	it('replaces ufrag and pwd and keeps every other line', () => {
		const offer = 'v=0\r\na=ice-ufrag:abcd\r\na=ice-pwd:efghijklmnopqrstuvwxyz12\r\na=mid:0\r\n';
		expect(withIceCredential(offer, 'Credential0123456789Credential01')).toBe(
			'v=0\r\na=ice-ufrag:Credential0123456789Credential01\r\na=ice-pwd:Credential0123456789Credential01\r\na=mid:0\r\n'
		);
	});
});

describe('parsePairing', () => {
	it('parses a valid payload', () => {
		expect(parsePairing(encode({ ...wire, n: 'Lucas-MacBook.local' }))).toEqual({
			...pairing,
			hostname: 'Lucas-MacBook.local'
		});
	});

	it('accepts an empty host list', () => {
		expect(parsePairing(encode({ ...wire, h: [] })).hosts).toEqual([]);
	});

	it.each([
		['not base64', '%%%'],
		['not JSON', btoa('nope')],
		['unknown version', encode({ ...wire, v: 2 })],
		['bad host', encode({ ...wire, h: ['192.168.1.256'] })],
		['SDP injection in hostname', encode({ ...wire, n: 'a.local\r\na=evil' })],
		['port out of range', encode({ ...wire, p: 70000 })],
		['short fingerprint', encode({ ...wire, f: 'AB:CD' })],
		['short ufrag', encode({ ...wire, u: 'abc' })],
		['missing token', encode({ ...wire, k: undefined })]
	])('rejects %s', (_, encoded) => {
		expect(() => parsePairing(encoded)).toThrow(PairingError);
	});
});

describe('authMac', () => {
	it('is the hex HMAC-SHA256 of the nonce keyed with the token', async () => {
		const nonce = 'fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210';
		// printf %s <nonce> | openssl dgst -sha256 -hmac <token>
		expect(await authMac(TOKEN, nonce)).toBe('4ce32973405f130a885fc346f0394d9077298ec3d78d71433f1a4d3d99573adf');
	});
});

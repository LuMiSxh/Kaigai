// Wire protocol shared with `crates/kaigai-companion/src/protocol.rs`.
// Keep both files in sync; the server sends `protocol` in `hello`.

export const PROTOCOL_VERSION = 1;

export type SessionStatus =
	| 'idle'
	| 'starting'
	| 'loading'
	| 'buffering'
	| 'running'
	| 'reconnecting'
	| 'stopping'
	| 'failed';

export interface Cue {
	startMs: number;
	endMs: number;
	text: string;
}

export interface Appearance {
	fontSizePx: number;
	fontWeight: number;
	textColor: string;
	backgroundColor: string;
	backgroundOpacity: number;
}

export type ServerMessage =
	| {
			type: 'hello';
			protocol: number;
			version: string;
			status: SessionStatus;
			streamUrl: string | null;
			/** Absent on desktops that cannot restart transcription at an offset. */
			startMs?: number;
			appearance: Appearance;
			history: Cue[];
	  }
	| { type: 'history'; cues: Cue[] }
	| { type: 'status'; status: SessionStatus; streamUrl: string | null; startMs?: number }
	| ({ type: 'subtitle' } & Cue)
	| { type: 'partial'; stable: string; unstable: string; revision: number }
	| { type: 'clear' }
	| { type: 'error'; message: string }
	| { type: 'progress'; processedMs: number; latencyMs: number }
	| { type: 'appearance'; appearance: Appearance };

export type ClientMessage =
	| { type: 'start'; url: string }
	| { type: 'seek'; url: string; fromMs: number }
	| { type: 'startSystemAudio' }
	| { type: 'stop' };

export function isActive(status: SessionStatus): boolean {
	return status !== 'idle' && status !== 'failed';
}

export const STATUS_LABEL: Record<SessionStatus, string> = {
	idle: 'Idle',
	starting: 'Starting…',
	loading: 'Loading model…',
	buffering: 'Buffering audio…',
	running: 'Live',
	reconnecting: 'Reconnecting…',
	stopping: 'Stopping…',
	failed: 'Failed'
};

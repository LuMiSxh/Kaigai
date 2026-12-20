const ID = /^[\w-]{11}$/;

/** Extract the 11-character video ID from the common YouTube URL shapes. */
export function youtubeVideoId(raw: string | null | undefined): string | null {
	if (!raw) return null;
	let url: URL;
	try {
		url = new URL(raw.trim());
	} catch {
		return null;
	}
	const host = url.hostname.replace(/^(www|m|music)\./, '');
	if (host === 'youtu.be') {
		const id = url.pathname.slice(1).split('/')[0];
		return ID.test(id) ? id : null;
	}
	if (host !== 'youtube.com' && host !== 'youtube-nocookie.com') return null;
	const v = url.searchParams.get('v');
	if (v && ID.test(v)) return v;
	const [kind, id] = url.pathname.split('/').filter(Boolean);
	if (['live', 'shorts', 'embed', 'v'].includes(kind) && id && ID.test(id)) return id;
	return null;
}

let apiReady: Promise<typeof YT> | null = null;

/** Load the YouTube IFrame Player API once. */
export function loadYouTubeApi(): Promise<typeof YT> {
	apiReady ??= new Promise((resolve, reject) => {
		if (window.YT?.Player) return resolve(window.YT);
		const previous = window.onYouTubeIframeAPIReady;
		window.onYouTubeIframeAPIReady = () => {
			previous?.();
			resolve(window.YT);
		};
		const script = document.createElement('script');
		script.src = 'https://www.youtube.com/iframe_api';
		script.onerror = () => {
			apiReady = null;
			reject(new Error('Could not load the YouTube player. Are you online?'));
		};
		document.head.append(script);
	});
	return apiReady;
}

/** `getVideoData()` is undocumented but has exposed `isLive` for years. */
export function playerIsLive(player: YT.Player): boolean | null {
	const data = (player as unknown as { getVideoData?: () => { isLive?: boolean } }).getVideoData?.();
	return typeof data?.isLive === 'boolean' ? data.isLive : null;
}

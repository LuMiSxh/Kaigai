/** `#rrggbb` + opacity → `rgb(r g b / a)`. */
export function withOpacity(hex: string, opacity: number): string {
	const match = /^#?([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(hex);
	if (!match) return `rgb(0 0 0 / ${opacity})`;
	const [r, g, b] = match.slice(1).map((part) => parseInt(part, 16));
	return `rgb(${r} ${g} ${b} / ${opacity})`;
}

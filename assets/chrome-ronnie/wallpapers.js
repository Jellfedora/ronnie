// Ronnie's wallpapers (src/ui/colors.rs), for the new tab and the sites put in Ronnie's colors: where
// (fractions of the window), how big, which color, how strong.
const WALLPAPERS = {
  aurore: [[0.12, 0.08, 620, 0x7c3aed, 0.55], [0.92, 0.18, 600, 0x0ea5a4, 0.5], [0.6, 1.08, 620, 0xdb2777, 0.42]],
  braise: [[0.1, 0.1, 640, 0xea580c, 0.5], [0.92, 0.22, 600, 0xdc2626, 0.42], [0.55, 1.08, 640, 0xf59e0b, 0.4]],
  ocean: [[0.12, 0.08, 620, 0x2563eb, 0.52], [0.9, 0.2, 600, 0x0ea5a4, 0.48], [0.58, 1.08, 640, 0x6366f1, 0.4]],
  noel: [[0.14, 0.04, 700, 0x10b981, 0.42], [0.86, 0.1, 640, 0x1d6fd8, 0.36], [0.5, 1.12, 720, 0xe11d48, 0.34]],
};

function rgba(hex, alpha) {
  const v = typeof hex === "number" ? hex : parseInt(hex.slice(1), 16);
  return `rgba(${(v >> 16) & 255}, ${(v >> 8) & 255}, ${v & 255}, ${alpha})`;
}

function spotsCss(name, dark) {
  const k = dark ? 1 : 0.55;
  const spots = WALLPAPERS[name] || WALLPAPERS.aurore;
  return spots
    .map(([x, y, r, c, a]) => `radial-gradient(circle ${r}px at ${x * 100}% ${y * 100}%, ${rgba(c, a * k)}, transparent)`)
    .join(", ");
}

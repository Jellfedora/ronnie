// Ronnie — Outlook in Ronnie's colors: Outlook's web app takes its colors from Fluent's variables (those of
// Fluent UI 9, and the older Fabric ones), declared again on its blocks down the page; they are given
// Ronnie's theme on every element (look.json, written by Ronnie),
// from the page's first moment (the last colors seen, kept), then again when Ronnie's change.
(() => {
  "use strict";
  if (window.__ronnieOutlookTheme) return;
  window.__ronnieOutlookTheme = true;

  const hex = (c) => {
    const v = parseInt(c.slice(1), 16);
    return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  };
  const css = (rgb, a = 1) => (a >= 1 ? `rgb(${rgb.map(Math.round).join(", ")})` : `rgba(${rgb.map(Math.round).join(", ")}, ${a})`);
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

  function sheet(look) {
    const dark = look.dark !== false;
    const base = hex(look.base);
    const panel = hex(look.panel);
    const text = hex(look.text);
    const muted = hex(look.muted);
    const accent = hex(look.accent);
    const toward = dark ? [255, 255, 255] : [0, 0, 0];
    const away = dark ? [0, 0, 0] : [255, 255, 255];
    const up = (c, t) => css(mix(c, toward, t));
    const onAccent = dark ? css(base) : "#ffffff";
    const v9 = {
      "--colorNeutralBackground1": css(base),
      "--colorNeutralBackground1Hover": up(base, 0.06),
      "--colorNeutralBackground1Pressed": up(base, 0.1),
      "--colorNeutralBackground1Selected": up(base, 0.1),
      "--colorNeutralBackground2": css(panel),
      "--colorNeutralBackground2Hover": up(panel, 0.06),
      "--colorNeutralBackground2Pressed": up(panel, 0.1),
      "--colorNeutralBackground2Selected": up(panel, 0.1),
      "--colorNeutralBackground3": css(mix(panel, away, 0.15)),
      "--colorNeutralBackground3Hover": up(panel, 0.04),
      "--colorNeutralBackground3Selected": up(panel, 0.08),
      "--colorNeutralBackground4": css(mix(panel, away, 0.25)),
      "--colorNeutralBackground5": css(mix(panel, away, 0.35)),
      "--colorNeutralBackground6": up(base, 0.04),
      "--colorNeutralBackgroundStatic": css(panel),
      "--colorNeutralBackgroundInverted": css(text),
      "--colorSubtleBackgroundHover": up(base, 0.07),
      "--colorSubtleBackgroundPressed": up(base, 0.11),
      "--colorSubtleBackgroundSelected": up(base, 0.1),
      "--colorNeutralForeground1": css(text),
      "--colorNeutralForeground1Hover": css(text),
      "--colorNeutralForeground1Selected": css(text),
      "--colorNeutralForeground2": css(mix(text, muted, 0.35)),
      "--colorNeutralForeground2Hover": css(text),
      "--colorNeutralForeground3": css(muted),
      "--colorNeutralForeground4": css(mix(muted, base, 0.2)),
      "--colorNeutralStroke1": up(base, 0.16),
      "--colorNeutralStroke2": up(base, 0.1),
      "--colorNeutralStroke3": up(base, 0.07),
      "--colorNeutralStrokeAccessible": css(muted),
      "--colorBrandBackground": css(accent),
      "--colorBrandBackgroundHover": css(mix(accent, toward, 0.12)),
      "--colorBrandBackgroundPressed": css(mix(accent, away, 0.12)),
      "--colorBrandBackgroundSelected": css(mix(accent, away, 0.08)),
      "--colorBrandBackground2": css(accent, 0.18),
      "--colorBrandForeground1": css(accent),
      "--colorBrandForeground2": css(mix(accent, toward, 0.15)),
      "--colorBrandForegroundLink": css(accent),
      "--colorBrandForegroundLinkHover": css(mix(accent, toward, 0.15)),
      "--colorCompoundBrandForeground1": css(accent),
      "--colorCompoundBrandBackground": css(accent),
      "--colorCompoundBrandStroke": css(accent),
      "--colorBrandStroke1": css(accent),
      "--colorNeutralForegroundOnBrand": onAccent,
      "--colorNeutralForegroundInverted": css(base),
    };
    // Fabric's (in dark mode, « white » is the background and « black » the text).
    const v8 = {
      "--white": css(base),
      "--bodyBackground": css(base),
      "--neutralLighterAlt": up(base, 0.03),
      "--neutralLighter": up(base, 0.06),
      "--neutralLight": up(base, 0.1),
      "--neutralQuaternaryAlt": up(base, 0.14),
      "--neutralQuaternary": up(base, 0.18),
      "--neutralTertiaryAlt": up(base, 0.26),
      "--neutralTertiary": css(mix(muted, base, 0.3)),
      "--neutralSecondaryAlt": css(muted),
      "--neutralSecondary": css(muted),
      "--neutralPrimaryAlt": css(mix(text, muted, 0.3)),
      "--neutralPrimary": css(text),
      "--neutralDark": css(text),
      "--black": css(text),
      "--bodyText": css(text),
      "--themePrimary": css(accent),
      "--themeSecondary": css(mix(accent, toward, 0.1)),
      "--themeTertiary": css(mix(accent, base, 0.35)),
      "--themeDark": css(mix(accent, toward, 0.2)),
      "--themeDarkAlt": css(mix(accent, toward, 0.1)),
      "--themeDarker": css(mix(accent, toward, 0.3)),
      "--themeLight": css(mix(accent, base, 0.55)),
      "--themeLighter": css(mix(accent, base, 0.75)),
      "--themeLighterAlt": css(mix(accent, base, 0.88)),
    };
    // Outlook's own: its surfaces (backgrounds, whatever « primary » says elsewhere: the mails' cards, the
    // page, its edges) and its header.
    const deep = css(mix(panel, away, 0.25));
    const outlook = {
      "--neutralPrimarySurface": css(base),
      "--neutralSecondarySurface": css(panel),
      "--neutralTertiarySurface": deep,
      "--themeSecondarySurfaceSelected": css(mix(accent, base, 0.75)),
      "--headerBackground": deep,
      "--headerButtonsBackground": deep,
      "--headerButtonsBackgroundHover": up(panel, 0.1),
      "--headerButtonsBackgroundSearch": deep,
      "--headerButtonsBackgroundSearchHover": up(panel, 0.1),
      "--headerSearchBoxBackground": css(base),
      "--headerSearchPlaceholderText": css(muted),
      "--headerSearchFilters": css(accent),
      "--headerSearchFiltersHover": css(mix(accent, toward, 0.15)),
      "--headerTextIcons": css(muted),
      "--headerBrandText": css(accent),
    };
    const vars = Object.entries({ ...v9, ...v8, ...outlook })
      .map(([k, v]) => `${k}: ${v} !important;`)
      .join(" ");
    // On every element: Outlook declares them again on its own blocks (Fluent's providers), down the page.
    return `:root, :root * { ${vars} }
:root { color-scheme: ${dark ? "dark" : "light"}; }
html, body { background: ${css(base)} !important; }
::selection { background: ${css(accent, 0.35)}; }`;
  }

  let style = null;
  function put(text) {
    if (!style) {
      style = document.createElement("style");
      style.id = "ronnie-outlook-theme";
    }
    style.textContent = text;
    // Last in the page, so that it comes after Outlook's own.
    const parent = document.head || document.documentElement;
    if (style.parentNode !== parent || style !== parent.lastElementChild) parent.appendChild(style);
  }

  function refresh() {
    try {
      chrome.runtime.sendMessage({ type: "look" }, (look) => {
        if (chrome.runtime.lastError || !look || look.error) return;
        const text = sheet(look);
        if (style && style.textContent === text) return;
        put(text);
        chrome.storage.local.set({ outlookTheme: text });
      });
    } catch {}
  }

  chrome.storage.local.get("outlookTheme", (stored) => {
    if (stored && stored.outlookTheme) put(stored.outlookTheme);
    refresh();
  });
  // Outlook adds its styles as it goes: ours kept last.
  document.addEventListener("DOMContentLoaded", () => style && put(style.textContent));
  setInterval(() => {
    if (style) put(style.textContent);
  }, 3000);
  setInterval(refresh, 15000);
})();

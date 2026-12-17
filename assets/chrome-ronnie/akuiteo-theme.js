// Ronnie — Akuiteo (the company's CRM and ERP) in Ronnie's colors. Akuiteo has a light and a dark theme, each
// one a style sheet (#akuiteo-theme, and #syncfusion-theme for its calendars and tables): the one as dark as
// Ronnie's is read, its colors are turned into those of Ronnie's theme (look.json, written by Ronnie), and
// it takes the place of Akuiteo's. Colors that mean something (a status, a tag, an error) are left alone.
(() => {
  "use strict";
  if (window.__ronnieAkuiteoTheme) return;
  window.__ronnieAkuiteoTheme = true;

  const WHITE = [255, 255, 255];
  const BLACK = [0, 0, 0];
  const hex = (c) => {
    const v = parseInt(c.slice(1), 16);
    return [(v >> 16) & 255, (v >> 8) & 255, v & 255];
  };
  const css = (c, a = 1) => (a >= 1 ? `rgb(${c.map(Math.round).join(", ")})` : `rgba(${c.map(Math.round).join(", ")}, ${a})`);
  const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

  // A color of the sheet, as [r, g, b], alpha.
  function parse(text) {
    if (text === "white") return [WHITE, 1];
    if (text[0] === "#") {
      let h = text.slice(1);
      if (h.length < 5) h = [...h].map((c) => c + c).join("");
      const n = (i) => parseInt(h.slice(i, i + 2), 16);
      return [[n(0), n(2), n(4)], h.length > 6 ? n(6) / 255 : 1];
    }
    const n = text.match(/[\d.]+/g).map(Number);
    return [n.slice(0, 3), n.length > 3 ? n[3] : 1];
  }

  function hsl([r, g, b]) {
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    const d = max - min;
    const l = (max + min) / 510;
    if (!d) return [0, 0, l];
    const h = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return [h * 60, d / (255 - Math.abs(max + min - 255)), l];
  }

  // Akuiteo's blue (and its lighter and darker ones) and its pink: Ronnie's accent.
  function branded(c) {
    const [h, s] = hsl(c);
    return s > 0.42 && ((h > 190 && h < 245) || (h > 305 && h < 335));
  }

  function palette(look) {
    const dark = look.dark !== false;
    const p = { dark, base: hex(look.base), panel: hex(look.panel), text: hex(look.text), muted: hex(look.muted), accent: hex(look.accent) };
    const light = (c) => 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    p.onAccent = light(p.accent) > 140 ? mix(p.base, BLACK, dark ? 0.35 : 0.8) : WHITE;
    return p;
  }

  function turned(c, a, p) {
    const [, s, l] = hsl(c);
    if (branded(c)) {
      if (p.dark) return css(l < 0.3 ? mix(p.accent, p.base, 0.75) : l < 0.39 ? mix(p.accent, p.base, 0.6) : l > 0.7 ? mix(p.accent, p.text, 0.45) : p.accent, a);
      return css(l > 0.8 ? mix(p.accent, p.base, 0.8) : l < 0.3 ? mix(p.accent, BLACK, 0.25) : p.accent, a);
    }
    // The grays, and the bluish ones of the surfaces.
    if (s > 0.35 && l > 0.08 && l < 0.92) return null;
    if (p.dark) {
      if (l > 0.9) return css(p.text, a);
      if (l > 0.55) return css(mix(p.muted, p.text, (l - 0.55) / 0.45), a);
      if (l < 0.1) return null;
      // The surfaces: from the page (the darkest) to what is put over it.
      return css(mix(p.base, WHITE, Math.max(0, l - 0.114) * 0.45), a);
    }
    if (l > 0.975) return css(p.base, a);
    if (l > 0.5) return css(mix(p.base, p.text, (1 - l) * 0.9), a);
    return css(mix(p.text, p.muted, Math.min(1, l * 1.6)), a);
  }

  const COLOR = /\bwhite\b|#[0-9a-fA-F]{3,8}\b|rgba?\([\d.]+, ?[\d.]+, ?[\d.]+(?:, ?[\d.]+)?\)/g;
  const MEANS = /status|tag|customer|-type-bg|day-off|workday|on-light|warn|error|shadow/;
  const SURFACE = /background|container-color|surface/;
  // Written over the accent, by its name (in the rules that declare every variable at once).
  const OVER = /on-primary|(button-filled|button-protected|fab|badge).*(text|icon|foreground)-color|checkmark-color/;

  // `sheet` in Ronnie's colors.
  function recolored(sheet, p) {
    return sheet.replace(/\{([^{}]+)\}/g, (_, body) => {
      const decls = body.split(";").map((d) => {
        const i = d.indexOf(":", d.trimStart().startsWith("--") ? 2 : 0);
        return i < 0 ? [d, null] : [d.slice(0, i).trim(), d.slice(i + 1)];
      });
      // What is written over the accent: dark or light, as it reads best.
      const all = decls.length > 30;
      const onAccent = !all && decls.some(([k, v]) => v && SURFACE.test(k) && (v.match(COLOR) || []).some((c) => parse(c)[1] > 0.8 && branded(parse(c)[0])));
      return `{${decls
        .map(([k, v]) => {
          if (v == null) return k;
          if (MEANS.test(k) || v.includes("url(")) return `${k}:${v}`;
          const value = v.replace(COLOR, (c) => {
            const [rgb, a] = parse(c);
            // Black put behind something: a pane like the others.
            if (p.dark && a > 0.5 && SURFACE.test(k) && !hsl(rgb)[2]) return css(mix(p.base, WHITE, 0.03), a);
            if ((all ? OVER.test(k) : onAccent && !SURFACE.test(k)) && hsl(rgb)[2] > 0.95) return css(p.onAccent, a);
            return turned(rgb, a, p) || c;
          });
          return `${k}:${value}`;
        })
        .join(";")}}`;
    });
  }

  // What the colors alone don't give: Ronnie's wallpaper, the panes of glass over it, its round corners.
  function extra(look, p) {
    const up = (c, t) => css(mix(c, p.dark ? WHITE : BLACK, t));
    const edge = p.dark ? "rgba(255, 255, 255, 0.12)" : "rgba(0, 0, 0, 0.1)";
    const hover = p.dark ? "rgba(255, 255, 255, 0.07)" : "rgba(0, 0, 0, 0.05)";
    const glass = css(p.panel, p.dark ? 0.55 : 0.62);
    const pane = css(mix(p.panel, p.base, 0.3), 0.96);
    const vars = {
      "--ak-sys-content-primary-color": css(p.accent),
      "--ak-sys-content-action-primary": css(p.onAccent),
      "--ak-sys-content-neutral-on-primary": css(p.onAccent),
      "--ak-sys-content-action-tertiary": css(p.muted),
      "--ak-sys-content-neutral-default-medium": css(mix(p.text, p.muted, 0.6)),
      "--ak-sys-content-neutral-default-low": css(p.muted),
      "--ak-sys-content-neutral-title-section": css(p.accent),
      "--ak-sys-surface-neutral-structural": glass,
      "--ak-sys-surface-neutral-header": glass,
      "--ak-sys-surface-action-secondary-default": hover,
      "--ak-sys-surface-action-secondary-hover": css(p.accent, 0.16),
      "--ak-sys-surface-action-selected-default": css(p.accent, 0.2),
      "--ak-sys-surface-action-selected-hover": css(p.accent, 0.28),
      "--ak-sys-surface-action-unselected-default": hover,
      "--ak-sys-surface-action-unselected-hover": edge,
      "--ak-sys-surface-neutral-container-hover-high": css(p.accent, 0.16),
      "--ak-sys-border-action-tertiary": up(p.base, 0.2),
      "--ak-sys-border-container-default": edge,
      "--ak-sys-border-container-medium": up(p.base, 0.2),
      "--ak-sys-border-container-high": css(p.muted),
      "--ak-sys-utility-scrollbar": up(p.base, 0.2),
    };
    return `:root { color-scheme: ${p.dark ? "dark" : "light"}; ${Object.entries(vars).map(([k, v]) => `${k}: ${v} !important;`).join(" ")} }
html { background: ${spotsCss(look.wallpaper, p.dark)}, ${css(p.base)} !important; background-attachment: fixed !important; }
body { background: transparent !important; font-family: ${FONT} !important; }
::selection { background: ${css(p.accent, 0.35)}; }
.mat-drawer-container, .mat-sidenav-container, .mat-drawer-content { background: transparent !important; }
com-application-header .mat-toolbar { background: ${glass} !important; border-bottom-color: ${edge} !important; }
.mat-drawer.mat-drawer-side { background: ${glass} !important; border-right: 1px solid ${edge} !important; }
.mat-drawer:not(.mat-drawer-side) { background: ${pane} !important; }
akm-side-dock button.mat-mdc-list-item.akm-menu-entry { border: 0 !important; border-radius: 10px !important; margin: 2px 8px !important; width: calc(100% - 16px) !important; background: transparent !important; box-shadow: none !important; }
akm-side-dock .mat-mdc-list-item:hover { background: ${hover} !important; }
akm-side-dock .mat-mdc-list-item.item-selected { background: ${css(p.accent, 0.18)} !important; }
akm-side-dock .mat-mdc-list-item.item-selected * { color: ${css(p.accent)} !important; }
.mdc-button, .mat-mdc-icon-button[class*="mat-"] { border-radius: 10px !important; }
.mat-mdc-card, .mat-expansion-panel, .mat-button-toggle-group { border-radius: 14px !important; }
.mat-mdc-dialog-surface, .mat-mdc-menu-panel, .mat-mdc-select-panel, .mat-mdc-autocomplete-panel, .mat-datepicker-content, .e-popup.e-popup-open { border: 1px solid ${edge} !important; border-radius: 14px !important; }
akm-akuiteo-copyright * { color: ${css(p.muted)} !important; }
.com-expansion-panel { background: ${glass} !important; border-radius: 14px !important; overflow: hidden; }
.com-expansion-panel-header { background: ${hover} !important; border-radius: 0 !important; }
.mat-toolbar.mat-primary { background: ${css(p.accent, 0.14)} !important; border-bottom: 1px solid ${edge}; }
.mat-toolbar.mat-primary, .mat-toolbar.mat-primary * { color: ${css(p.text)} !important; }
.com-apps-content { background: ${pane} !important; border: 1px solid ${edge}; border-radius: 14px !important; }
ak-bar-chart svg { background: ${edge} !important; border-color: transparent !important; }
.com-photo-container { background: ${css(mix(p.accent, p.base, 0.7))} !important; color: ${css(p.text)} !important; border-width: 2px !important; }`;
  }

  // Akuiteo's own drawings (its "fak" font) in the side menu, and the ones Font Awesome has for them.
  const ICONS = {
    "portail-collab": "f2bd", "employee-agenda": "f073", "employee-absence": "f5ca", "employee-expense": "f543",
    "employee-services": "f562", "employee-internal-request": "f01c", "employee-add-time": "f017", "employee-valid-time": "f274",
    "portail-manager": "f508", "manager-approval": "f058", "manager-absence-validation": "f274", "manager-expense-validation": "f543",
    "manager-services-validation": "f46c", "portail-crm": "f0c0", "portail-reporting": "e0e3", "sales-crm": "f0c0",
    "sales-customers": "f1ad", "sales-opportunity": "f648", "sales-quote": "f15c", "sales-order": "f07a", "sales-delivery": "f0d1",
    "sales-invoice": "f570", "sales-invoicing-tables": "f00b", "sales-product-sold": "f466", "sales-todo": "f0ae",
    "sales-campaign": "f0a1", "supplier-order": "f474", "supplier-invoice": "f571", "maintenance-contract": "f56c",
    "request-intervention": "f7d9", "sprintcard": "f0db", "superpowers": "f70c",
  };
  // Google's icons, written by their name: the same from Font Awesome, like all the others.
  const LIGATURES = { help_outline: "f059", apps: "e196" };
  const FONT = '-apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif';
  const FINE = '"Font Awesome 7 Pro"';

  // Akuiteo's shapes brought up to date: a side menu put on the page as a card, fine icons, quieter bars.
  function modern(p) {
    const edge = p.dark ? "rgba(255, 255, 255, 0.1)" : "rgba(0, 0, 0, 0.09)";
    const hover = p.dark ? "rgba(255, 255, 255, 0.06)" : "rgba(0, 0, 0, 0.045)";
    const card = css(p.panel, p.dark ? 0.5 : 0.65);
    const solid = css(mix(p.base, p.panel, 0.5));
    const accent = css(p.accent);
    const text = css(p.text);
    const quiet = css(mix(p.text, p.muted, 0.45));
    const faint = css(mix(p.text, p.muted, 0.7), 0.6);
    const menu = "akm-side-dock button.mat-mdc-list-item.akm-menu-entry";
    const folded = "button.mat-mdc-list-item.akm-menu-entry.akm-menu-entry.akm-menu-entry";
    const icons = Object.entries(ICONS)
      .map(([name, code]) => `akm-side-dock .side-dock-item-icon.fa-${name} { --fa: "\\${code}" !important; }`)
      .join("\n");
    const ligatures = Object.entries(LIGATURES)
      .map(([name, code]) => `.material-icons[data-ronnie-icon="${name}"]::before { content: "\\${code}"; }`)
      .join("\n");
    return `
/* One font everywhere, but for what draws icons, and Syncfusion's blocks. */
body :not(i, .mat-icon, .material-icons, [class*="fa-"], [class^="e-"], [class*=" e-"]) { font-family: ${FONT} !important; }

/* Icons: fine ones, but where being filled says something (a favorite, a colored dot). */
.fas:not(.fa-circle, .fa-square, .fa-star, .fa-bookmark, .fa-flag, .fa-heart, .fa-caret-down, .fa-caret-up, .fa-caret-right, .fa-caret-left) { font-weight: 400 !important; }
.fad { font-family: ${FINE} !important; font-weight: 400 !important; }
.fad::before { opacity: 1 !important; color: inherit !important; position: static !important; }
.fad::after { content: none !important; }
akm-side-dock .side-dock-item-icon { font-family: ${FINE} !important; font-weight: 400 !important; }
${icons}
.mat-icon.material-icons.material-icons.material-icons[data-ronnie-icon] { font-size: 0 !important; display: inline-flex !important; align-items: center; justify-content: center; }
.material-icons[data-ronnie-icon]::before { font: 400 20px/1 ${FINE}; }
${ligatures}

/* Header: on the wallpaper itself, its buttons in a row of their own size. */
com-application-header .mat-toolbar { background: transparent !important; border-bottom: 0 !important; box-shadow: none !important; }
com-application-header .mat-mdc-icon-button { width: 38px !important; height: 38px !important; padding: 0 !important; margin: 0 2px !important; display: inline-flex !important; align-items: center; justify-content: center; border-radius: 10px !important; color: ${quiet} !important; }
com-application-header .mat-mdc-icon-button:hover { background: ${hover} !important; color: ${text} !important; }
com-application-header .mat-mdc-icon-button .mat-icon { font-size: 20px !important; line-height: 1 !important; width: auto !important; height: auto !important; color: inherit !important; }
com-application-header .com-photo-container { width: 36px !important; height: 36px !important; font-size: 13px !important; font-weight: 600 !important; }
com-application-header .application-name-container { font-weight: 600 !important; }
com-application-header .com-breadcrumb { color: ${quiet} !important; font-size: 16px !important; }

/* Side menu. */
.mat-drawer.mat-drawer-side { background: transparent !important; border: 0 !important; }
.mat-drawer.mat-drawer-side > .mat-drawer-inner-container { box-sizing: border-box; width: auto !important; height: calc(100% - 14px) !important; margin: 2px 0 12px 12px; background: ${card} !important; border: 1px solid ${edge}; border-radius: 16px; overflow-x: hidden !important; }
akm-side-dock .akm-side-dock-menu, akm-side-dock .akm-menu-entries, akm-side-dock .akm-menu-entries .mat-mdc-action-list { width: 100% !important; box-sizing: border-box; }
akm-side-dock .akm-menu-entries .mat-mdc-action-list { padding: 8px 0 !important; }
${menu} { height: 38px !important; min-height: 38px !important; margin: 2px 8px !important; width: calc(100% - 16px) !important; padding: 0 10px !important; align-items: center !important; transition: background 0.12s; }
${menu} .side-dock-item-icon { width: 20px !important; height: 20px !important; margin: 0 12px 0 0 !important; font-size: 17px !important; line-height: 20px !important; text-align: center; align-self: center !important; color: ${quiet} !important; }
${menu} .mdc-list-item__content { align-self: center !important; flex: 1 1 0 !important; width: auto !important; min-width: 0; padding: 0 !important; }
${menu} .akm-side-content { font-size: 13.5px !important; font-weight: 500; color: ${quiet} !important; }
${menu} .akm-side-dock-item-content.mat-icon { font-size: 11px !important; color: ${faint} !important; margin: 0 !important; }
${menu}:hover :is(.side-dock-item-icon, .akm-side-content) { color: ${text} !important; }
${menu}.item-with-children-selected :is(.side-dock-item-icon, .akm-side-content) { color: ${text} !important; font-weight: 600; }
${menu}.item-selected { background: ${css(p.accent, 0.18)} !important; }
${menu}.item-selected :is(.side-dock-item-icon, .akm-side-content) { color: ${accent} !important; font-weight: 600; }
${menu}.akm-menu-entry-depth-1 { padding: 0 4px 0 14px !important; }
${menu}.akm-menu-entry-depth-1 .side-dock-item-icon { margin-right: 8px !important; font-size: 15px !important; }
${menu}.akm-menu-entry-depth-1 .akm-side-content { font-size: 13px !important; }
akm-side-dock .akm-side-dock-menu > .mat-mdc-icon-button { color: ${faint} !important; }
akm-side-dock .akm-side-dock-menu-footer { width: auto !important; margin: 0 8px 8px !important; opacity: 0.45; transition: opacity 0.15s; }
akm-side-dock .akm-side-dock-menu-footer:hover { opacity: 1; }
akm-side-dock .akm-side-dock-menu-footer * { font-size: 11px !important; }
akm-side-dock .akm-side-dock-menu-footer .mat-icon { font-size: 14px !important; }

/* The side menu folded: its icons alone, in the middle. */
.side-dock.collapse .mat-drawer.mat-drawer-side > .mat-drawer-inner-container { margin: 2px 4px 12px 6px; border-radius: 12px; }
.side-dock.collapse :is(.akm-side-dock-menu, .akm-menu-entries, .akm-menu-entries .mat-mdc-action-list) { min-width: 0 !important; }
.side-dock.collapse ${folded} { justify-content: center !important; width: calc(100% - 6px) !important; margin: 2px 3px !important; padding: 0 !important; }
.side-dock.collapse ${folded} .side-dock-item-icon { margin: 0 !important; font-size: 16px !important; }
.side-dock.collapse ${folded} .mdc-list-item__content { display: none !important; }
.side-dock.collapse .akm-side-dock-menu .akm-side-dock-menu-footer { width: 100% !important; margin: 0 0 8px !important; }

/* Search: a thin line, and its button as the others. */
.toggle-collapsable-separator { height: 1px !important; background: ${edge} !important; }
.toggle-collapsable-magnifying-glass { border: 1px solid ${edge} !important; background: ${card} !important; color: ${quiet} !important; }
.toggle-collapsable:hover .toggle-collapsable-magnifying-glass { background: ${css(p.accent, 0.18)} !important; color: ${accent} !important; }
.search-bar { background: ${card} !important; border: 1px solid ${edge} !important; border-radius: 10px !important; box-shadow: none !important; }
.search-bar:focus-within { border-color: ${accent} !important; }
.search-bar .search-icon { color: ${quiet} !important; }

/* Fields: a box rather than a line under them. */
.mat-form-field-appearance-fill .mat-mdc-text-field-wrapper { padding: 0 10px !important; background: ${card} !important; border: 1px solid ${edge}; border-radius: 10px !important; }
.mat-form-field-appearance-fill .mat-mdc-text-field-wrapper:focus-within { border-color: ${accent}; }
.mat-form-field-appearance-fill .mdc-line-ripple { display: none !important; }
.mat-form-field-disabled .mdc-floating-label, .mat-form-field-disabled .mdc-floating-label * { color: ${faint} !important; }

/* Buttons, and what can't be pressed still readable. */
.mdc-button { font-weight: 600 !important; letter-spacing: 0 !important; box-shadow: none !important; }
.mdc-button:disabled, .mdc-button[disabled] { background: ${hover} !important; border-color: transparent !important; color: ${faint} !important; }
.mdc-button:disabled *, .mdc-button[disabled] * { color: inherit !important; }
.mat-mdc-unelevated-button:not(:disabled, .mat-primary, .akm-button, .mat-accent, .mat-warn) { background: ${hover} !important; color: ${quiet} !important; }
.mat-mdc-unelevated-button:not(:disabled, .mat-primary, .akm-button, .mat-accent, .mat-warn) * { color: inherit !important; }
.mat-button-toggle-group { background: ${card} !important; border: 1px solid ${edge} !important; border-radius: 10px !important; }

/* Tables: lines only between rows, the column kept in sight hiding what goes under it. */
.table-container { border: 1px solid ${edge} !important; border-radius: 12px !important; }
.mat-mdc-table th, .mat-mdc-table td { border-left: 0 !important; border-right: 0 !important; border-color: ${edge} !important; }
.mat-mdc-table .mat-mdc-header-cell { color: ${quiet} !important; font-weight: 600 !important; }
.mat-mdc-table .mat-mdc-table-sticky { background: ${solid} !important; }
`;
  }

  // The names of Google's icons, for the sheet to find them.
  function nameIcons() {
    for (const el of document.querySelectorAll(".material-icons")) {
      const name = el.textContent.trim();
      if (LIGATURES[name]) el.dataset.ronnieIcon !== name && (el.dataset.ronnieIcon = name);
      else if (el.dataset.ronnieIcon) delete el.dataset.ronnieIcon;
    }
  }

  let look = null;
  const styles = {};
  // What each one holds (read back from the page, the heavy one would cost at each of its changes).
  const texts = {};
  function put(id, text, after) {
    const el = (styles[id] ??= Object.assign(document.createElement("style"), { id: `ronnie-${id}` }));
    if (texts[id] !== text) el.textContent = texts[id] = text;
    const parent = after ? after.parentNode : document.head || document.documentElement;
    if (after ? after.nextSibling !== el : el.parentNode !== parent || el !== parent.lastElementChild) parent.insertBefore(el, after ? after.nextSibling : null);
  }

  // A theme's sheet (`link`) read, recolored, put in its place: right after it, for the sheets coming next to
  // still have the last word.
  const read = {};
  async function dress(link) {
    const p = palette(look);
    const href = link.href.replace(/-(light|dark)-theme/, `-${p.dark ? "dark" : "light"}-theme`);
    const key = href + JSON.stringify(look);
    if (read[link.id] === key) {
      if (styles[link.id]) put(link.id, texts[link.id], link);
      return;
    }
    read[link.id] = key;
    try {
      const r = await fetch(href);
      if (!r.ok) throw new Error(r.status);
      const text = recolored(await r.text(), p);
      if (read[link.id] !== key) return;
      put(link.id, text, link);
      link.disabled = true;
    } catch {
      delete read[link.id];
    }
  }

  function dressAll() {
    const link = document.getElementById("akuiteo-theme");
    if (!look || !link) return;
    // Akuiteo's own sheets left out once ours are there: what only they say would stay.
    for (const l of document.querySelectorAll("#akuiteo-theme, #syncfusion-theme")) if (styles[l.id] && !l.disabled) l.disabled = true;
    const p = palette(look);
    put("akuiteo-look", extra(look, p) + modern(p));
    nameIcons();
    dress(link);
    // Syncfusion's is heavy (4 MB): only where one of its blocks is.
    const heavy = document.getElementById("syncfusion-theme");
    if (heavy && document.querySelector(".e-control")) dress(heavy);
  }

  function refresh() {
    try {
      chrome.runtime.sendMessage({ type: "look" }, (got) => {
        if (chrome.runtime.lastError || !got || got.error || JSON.stringify(got) === JSON.stringify(look)) return;
        look = got;
        chrome.storage.local.set({ akuiteoLook: got });
        dressAll();
      });
    } catch {}
  }

  chrome.storage.local.get("akuiteoLook", (stored) => {
    if (stored && stored.akuiteoLook) look = stored.akuiteoLook;
    dressAll();
    refresh();
  });
  // The page's head read, then Akuiteo's blocks and styles added as it goes.
  let soon = 0;
  new MutationObserver(() => {
    if (!soon) soon = setTimeout(() => ((soon = 0), dressAll()), 100);
  }).observe(document, { childList: true, subtree: true });
  setInterval(refresh, 15000);
})();

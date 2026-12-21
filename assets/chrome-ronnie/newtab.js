// Ronnie's new tab: the clock, a search, the weather (Open-Meteo), RSS feeds and shortcuts, on glass panes
// in Ronnie's colors. Ronnie writes its theme and wallpaper in look.json, next to this page, at each start
// and each change; the page always follows them. What is set (the blocks shown and their
// order, the city, the feeds, the shortcuts) is kept in the browser's synced storage, and by Ronnie (in its
// backups, given back if the browser lost it); the feeds and the
// weather fetched, in its local one, for a while.
"use strict";

const FR = !(navigator.language || "fr").toLowerCase().startsWith("en");
const T = FR
  ? {
      morning: "Bonjour", afternoon: "Bon après-midi", evening: "Bonsoir", night: "Bonne nuit",
      search: "Rechercher sur le web", settings: "Personnaliser", close: "Fermer",
      you: "Ton prénom (pour te saluer)", blocks: "Afficher sur la page",
      clock: "Horloge", searchBlock: "Recherche", weather: "Météo", links: "Raccourcis", feeds: "Flux RSS",
      up: "Monter", down: "Descendre", remove: "Retirer",
      city: "Ville", cityAsk: "Chercher une ville…", find: "Chercher", here: "Ma position", noCity: "Aucune ville trouvée.",
      weatherEmpty: "Choisis une ville pour voir la météo.", chooseCity: "Choisir une ville", weatherFail: "Météo indisponible pour le moment.",
      feels: "ressenti", wind: "vent", humidity: "humidité", rain: "pluie",
      linkName: "Nom", linkUrl: "Adresse (https://…)", add: "Ajouter", linksEmpty: "Aucun raccourci pour l'instant.", addLink: "Ajouter un raccourci",
      feedUrl: "Adresse d'un flux ou d'un site", feedsEmpty: "Aucun flux pour l'instant.", addFeed: "Ajouter un flux",
      perFeed: "Articles par flux", suggestions: "Suggestions", feedFail: "Flux illisible ou injoignable.",
      feedAllow: "Chrome n'a pas encore le droit de lire ce site.", allow: "Autoriser",
      backup: "Sauvegarde", exportIt: "Exporter mes réglages", importIt: "Importer…", imported: "Réglages importés.",
      importFail: "Ce fichier n'est pas une sauvegarde du nouvel onglet Ronnie.", backupNote: "Ronnie garde déjà une copie de tes réglages dans sa sauvegarde journalière. Ici, un fichier avec ton prénom, ta ville, tes flux, tes raccourcis et tes blocs : à garder, ou à importer dans le Chrome d'un collègue.",
      denied: "Autorisation refusée par le navigateur.", notFeed: "Pas de flux RSS ou Atom à cette adresse.", adding: "Ajout…",
      refresh: "Actualiser", now: "à l'instant", min: (n) => `il y a ${n} min`, hours: (n) => `il y a ${n} h`, days: (n) => `il y a ${n} j`,
    }
  : {
      morning: "Good morning", afternoon: "Good afternoon", evening: "Good evening", night: "Good night",
      search: "Search the web", settings: "Customize", close: "Close",
      you: "Your first name (to greet you)", blocks: "Shown on the page",
      clock: "Clock", searchBlock: "Search", weather: "Weather", links: "Shortcuts", feeds: "RSS feeds",
      up: "Up", down: "Down", remove: "Remove",
      city: "City", cityAsk: "Find a city…", find: "Find", here: "My location", noCity: "No city found.",
      weatherEmpty: "Pick a city to see the weather.", chooseCity: "Pick a city", weatherFail: "Weather unavailable for now.",
      feels: "feels like", wind: "wind", humidity: "humidity", rain: "rain",
      linkName: "Name", linkUrl: "Address (https://…)", add: "Add", linksEmpty: "No shortcut yet.", addLink: "Add a shortcut",
      feedUrl: "A feed's or a site's address", feedsEmpty: "No feed yet.", addFeed: "Add a feed",
      perFeed: "Articles per feed", suggestions: "Suggestions", feedFail: "Feed unreadable or unreachable.",
      feedAllow: "Chrome may not read this site yet.", allow: "Allow",
      backup: "Backup", exportIt: "Export my settings", importIt: "Import…", imported: "Settings imported.",
      importFail: "This file isn't a backup of Ronnie's new tab.", backupNote: "Ronnie already keeps a copy of your settings in its daily backup. Here, a file with your name, your city, your feeds, your shortcuts and your blocks: to keep, or to import in a colleague's Chrome.",
      denied: "Permission refused by the browser.", notFeed: "No RSS or Atom feed at this address.", adding: "Adding…",
      refresh: "Refresh", now: "just now", min: (n) => `${n} min ago`, hours: (n) => `${n} h ago`, days: (n) => `${n} d ago`,
    };

// Ronnie's default look (Dracula, aurore), until look.json is read.
const DEFAULT_LOOK = { dark: true, base: "#282a36", panel: "#21222c", text: "#f8f8f2", muted: "#9aa1c4", accent: "#bd93f9", wallpaper: "aurore" };

const DEFAULTS = {
  name: "",
  blocks: [
    { id: "clock", on: true },
    { id: "search", on: true },
    { id: "links", on: true },
    { id: "weather", on: true },
    { id: "feeds", on: true },
  ],
  place: null,
  links: [],
  feeds: [],
  perFeed: 6,
  layout: 2,
};
const GRID_BLOCKS = ["links", "weather", "feeds"];

const SUGGESTED_FEEDS = [
  { title: "Le Monde", url: "https://www.lemonde.fr/rss/une.xml" },
  { title: "Korben", url: "https://korben.info/feed" },
  { title: "Hacker News", url: "https://hnrss.org/frontpage" },
  { title: "The Verge", url: "https://www.theverge.com/rss/index.xml" },
];

const FEED_TTL = 20 * 60 * 1000;
const WEATHER_TTL = 15 * 60 * 1000;

let settings = structuredClone(DEFAULTS);
let look = DEFAULT_LOOK;
let lastVisit = 0;

// Settings read (the browser's, Ronnie's, a file's), made whole. Those of before the blocks were laid one
// under the other (no `layout`), in the order of then: the shortcuts put first, under the search.
function complete(stored) {
  const all = { ...structuredClone(DEFAULTS), ...stored };
  all.blocks = all.blocks.map((b) => ({ ...b }));
  for (const b of DEFAULTS.blocks) if (!all.blocks.some((x) => x.id === b.id)) all.blocks.push({ ...b });
  if (!stored.layout) {
    const order = all.blocks.map((b) => b.id).filter((id) => GRID_BLOCKS.includes(id));
    if (order.join() === "weather,links,feeds") {
      const links = all.blocks.find((b) => b.id === "links");
      all.blocks = all.blocks.filter((b) => b !== links);
      all.blocks.splice(all.blocks.findIndex((b) => b.id === "weather"), 0, links);
    }
  }
  all.layout = DEFAULTS.layout;
  return all;
}

// ——— Colors ———

function applyLook() {
  const root = document.documentElement;
  const dark = look.dark !== false;
  root.classList.toggle("light", !dark);
  const base = dark ? look.base : "#eef0f6";
  const vars = {
    "--base": base,
    "--panel": look.panel,
    "--text": look.text,
    "--muted": look.muted,
    "--accent": look.accent,
    "--on-accent": dark ? look.base : "#ffffff",
    "--glass": rgba(look.panel, dark ? 0.55 : 0.62),
  };
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v);
  const wall = document.getElementById("wallpaper");
  if (!wall) return;
  wall.style.background = spotsCss(look.wallpaper, dark);
}

// The last look seen, put on at once (look.json comes a moment later).
try {
  const saved = JSON.parse(localStorage.getItem("look") || "null");
  if (saved) look = { ...DEFAULT_LOOK, ...saved };
  const savedSettings = JSON.parse(localStorage.getItem("settings") || "null");
  if (savedSettings) settings = complete(savedSettings);
} catch {}
applyLook();

async function readLook() {
  try {
    const r = await fetch(chrome.runtime.getURL("look.json"), { cache: "no-store" });
    if (!r.ok) return;
    const fresh = { ...DEFAULT_LOOK, ...(await r.json()) };
    if (JSON.stringify(fresh) !== JSON.stringify(look)) {
      look = fresh;
      localStorage.setItem("look", JSON.stringify(look));
      applyLook();
      if (!document.getElementById("drawer").hidden) renderDrawer();
    }
  } catch {}
}

// ——— Helpers ———

function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className = v;
    else if (k === "style") el.style.cssText = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) if (c != null && c !== false) el.append(c instanceof Node ? c : String(c));
  return el;
}

function svg(path) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("fill", "none");
  s.setAttribute("stroke", "currentColor");
  s.setAttribute("stroke-width", "2");
  s.setAttribute("stroke-linecap", "round");
  s.setAttribute("stroke-linejoin", "round");
  s.innerHTML = path;
  return s;
}
const GEAR =
  '<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>';

function favicon(url, size = 32) {
  const u = new URL(chrome.runtime.getURL("/_favicon/"));
  u.searchParams.set("pageUrl", url);
  u.searchParams.set("size", String(size));
  return u.toString();
}

// A site's icon (`px` wide), its initial instead if the browser has none.
function siteIcon(url, px) {
  const img = h("img", { src: favicon(url, px > 16 ? 64 : 32), alt: "", style: `width:${px}px;height:${px}px;border-radius:${px / 4}px` });
  img.addEventListener("error", () => {
    let letter = "?";
    try {
      letter = new URL(url).hostname.replace(/^www\./, "").charAt(0).toUpperCase();
    } catch {}
    img.replaceWith(h("span", { style: `width:${px}px;height:${px}px;border-radius:${px / 4}px;display:inline-grid;place-items:center;background:var(--picked);color:var(--accent);font-weight:600;font-size:${px * 0.55}px;flex:none` }, letter));
  });
  return img;
}

// A site's name from its address: its domain without www nor its ending (mail.google.com: Google).
function nameFromHost(url) {
  const parts = new URL(url).hostname.replace(/^www\./, "").split(".");
  // co.uk, com.fr…: the label before them.
  const k = parts.length > 2 && parts[parts.length - 2].length <= 3 ? parts.length - 3 : parts.length - 2;
  const main = parts[Math.max(0, k)] || parts[0];
  return main.charAt(0).toUpperCase() + main.slice(1);
}

// The site's own name (og:site_name, application-name, else its title's first part), when the extension
// may already read it; null otherwise.
async function siteName(url) {
  try {
    const origin = `${new URL(url).origin}/*`;
    if (!(await chrome.permissions.contains({ origins: [origin] }))) return null;
    const r = await fetch(url, { credentials: "omit", signal: AbortSignal.timeout(4000) });
    if (!r.ok) return null;
    const doc = new DOMParser().parseFromString(await r.text(), "text/html");
    const meta = (sel) => doc.querySelector(sel)?.getAttribute("content")?.trim();
    const name = meta('meta[property="og:site_name"]') || meta('meta[name="application-name"]') || doc.title.split(/\s[|\-–—·:]\s/)[0].trim();
    return name && name.length <= 40 ? name : null;
  } catch {
    return null;
  }
}

function normalizeUrl(text) {
  const t = text.trim();
  if (!t) return null;
  try {
    return new URL(/^[a-z]+:\/\//i.test(t) ? t : `https://${t}`).toString();
  } catch {
    return null;
  }
}

function ago(time) {
  const s = (Date.now() - time) / 1000;
  if (s < 60) return T.now;
  if (s < 3600) return T.min(Math.floor(s / 60));
  if (s < 86400) return T.hours(Math.floor(s / 3600));
  if (s < 30 * 86400) return T.days(Math.floor(s / 86400));
  return new Date(time).toLocaleDateString();
}

// Ronnie keeps a copy (in its daily backups), a moment after the last change.
let toRonnie = null;
function giveRonnie() {
  clearTimeout(toRonnie);
  toRonnie = setTimeout(() => {
    try {
      chrome.runtime.sendMessage({ type: "newtab-save", settings }, () => void chrome.runtime.lastError);
    } catch {}
  }, 1500);
}

async function save() {
  localStorage.setItem("settings", JSON.stringify(settings));
  await chrome.storage.sync.set({ ntp: settings });
  giveRonnie();
}

// The settings Ronnie kept (saved-settings.json, next to this page), when the browser has none of its own.
async function fromRonnie() {
  try {
    const r = await fetch(chrome.runtime.getURL("saved-settings.json"), { cache: "no-store" });
    if (!r.ok) return null;
    const got = await r.json();
    return got && typeof got === "object" && Array.isArray(got.blocks) ? got : null;
  } catch {
    return null;
  }
}

function shown(id) {
  return settings.blocks.find((b) => b.id === id)?.on !== false;
}

async function cached(key, ttl, fetcher, force = false) {
  const stored = (await chrome.storage.local.get(key))[key];
  if (!force && stored && Date.now() - stored.at < ttl) return stored.data;
  try {
    const data = await fetcher();
    await chrome.storage.local.set({ [key]: { at: Date.now(), data } });
    return data;
  } catch (e) {
    if (stored) return stored.data;
    throw e;
  }
}

// ——— Clock and search ———

function renderHero() {
  const hero = document.getElementById("hero");
  hero.hidden = !shown("clock");
  if (hero.hidden) return;
  const now = new Date();
  const hour = now.getHours();
  const hello = hour < 5 ? T.night : hour < 12 ? T.morning : hour < 18 ? T.afternoon : T.evening;
  const day = now.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
  hero.replaceChildren(
    h("div", { class: "time" }, now.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })),
    h("div", { class: "day" }, h("span", {}, hello, settings.name ? [" ", h("b", {}, settings.name)] : null), ` · ${day}`),
  );
}

function renderSearch() {
  const box = document.getElementById("search");
  box.hidden = !shown("search");
  if (box.hidden || box.firstChild) return;
  const input = h("input", { type: "search", placeholder: T.search, autocomplete: "off", spellcheck: "false" });
  const form = h(
    "form",
    {
      class: "glass",
      onsubmit: (e) => {
        e.preventDefault();
        const text = input.value.trim();
        if (text) chrome.search.query({ text, disposition: "CURRENT_TAB" });
      },
    },
    svg('<circle cx="11" cy="11" r="7"/><path d="m21 21-4.3-4.3"/>'),
    input,
  );
  form.firstChild.style.cssText = "width:18px;height:18px;color:var(--muted);flex:none";
  box.replaceChildren(form);
}

// ——— Weather ———

const WMO = {
  0: ["☀️", "Ciel dégagé", "Clear sky"],
  1: ["🌤️", "Plutôt dégagé", "Mainly clear"],
  2: ["⛅", "Partiellement nuageux", "Partly cloudy"],
  3: ["☁️", "Couvert", "Overcast"],
  45: ["🌫️", "Brouillard", "Fog"],
  48: ["🌫️", "Brouillard givrant", "Rime fog"],
  51: ["🌦️", "Bruine légère", "Light drizzle"],
  53: ["🌦️", "Bruine", "Drizzle"],
  55: ["🌧️", "Bruine forte", "Dense drizzle"],
  56: ["🌧️", "Bruine verglaçante", "Freezing drizzle"],
  57: ["🌧️", "Bruine verglaçante", "Freezing drizzle"],
  61: ["🌦️", "Pluie faible", "Light rain"],
  63: ["🌧️", "Pluie", "Rain"],
  65: ["🌧️", "Forte pluie", "Heavy rain"],
  66: ["🌧️", "Pluie verglaçante", "Freezing rain"],
  67: ["🌧️", "Pluie verglaçante", "Freezing rain"],
  71: ["🌨️", "Neige faible", "Light snow"],
  73: ["🌨️", "Neige", "Snow"],
  75: ["❄️", "Forte neige", "Heavy snow"],
  77: ["🌨️", "Grains de neige", "Snow grains"],
  80: ["🌦️", "Averses", "Showers"],
  81: ["🌧️", "Averses", "Showers"],
  82: ["⛈️", "Fortes averses", "Violent showers"],
  85: ["🌨️", "Averses de neige", "Snow showers"],
  86: ["❄️", "Averses de neige", "Snow showers"],
  95: ["⛈️", "Orage", "Thunderstorm"],
  96: ["⛈️", "Orage et grêle", "Thunderstorm, hail"],
  99: ["⛈️", "Orage et grêle", "Thunderstorm, hail"],
};
function wmo(code, day = true) {
  const w = WMO[code] || ["🌡️", "—", "—"];
  const icon = !day && code <= 1 ? "🌙" : w[0];
  return [icon, FR ? w[1] : w[2]];
}

async function fetchWeather(place, force) {
  const key = `weather:${place.lat.toFixed(3)},${place.lon.toFixed(3)}`;
  return cached(
    key,
    WEATHER_TTL,
    async () => {
      const u = new URL("https://api.open-meteo.com/v1/forecast");
      u.search = new URLSearchParams({
        latitude: place.lat,
        longitude: place.lon,
        current: "temperature_2m,apparent_temperature,weather_code,wind_speed_10m,relative_humidity_2m,is_day",
        daily: "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
        timezone: "auto",
        forecast_days: "5",
      });
      const r = await fetch(u);
      if (!r.ok) throw new Error(r.status);
      return r.json();
    },
    force,
  );
}

async function weatherCard(force) {
  const card = h("div", { class: "card glass weather" });
  const place = settings.place;
  if (!place) {
    card.append(
      h("div", { class: "muted ask" }, T.weatherEmpty),
      h("button", { class: "btn", onclick: () => openDrawer("weather") }, T.chooseCity),
      h("button", { class: "btn", onclick: () => locate().then(() => renderGrid()) }, T.here),
    );
    return card;
  }
  try {
    const w = await fetchWeather(place, force);
    const c = w.current;
    const [icon, label] = wmo(c.weather_code, c.is_day === 1);
    card.append(
      h("div", { class: "now" },
        h("div", { class: "big" }, icon),
        h("div", { class: "temp" }, `${Math.round(c.temperature_2m)}°`),
        h("div", {},
          h("div", { class: "what" }, label, h("span", { class: "muted" }, ` · ${place.name}`)),
          h("div", { class: "muted small" },
            `${T.feels} ${Math.round(c.apparent_temperature)}° · ${T.wind} ${Math.round(c.wind_speed_10m)} km/h · ${T.humidity} ${c.relative_humidity_2m} %`))),
      h("div", { class: "days" },
        w.daily.time.map((day, i) => {
          const d = new Date(`${day}T12:00`);
          const name = i === 0 ? (FR ? "Auj." : "Today") : d.toLocaleDateString(undefined, { weekday: "short" });
          const rain = w.daily.precipitation_probability_max?.[i];
          return h("div", { title: wmo(w.daily.weather_code[i])[1] },
            h("div", { class: "small muted" }, name),
            h("div", { class: "e" }, wmo(w.daily.weather_code[i])[0]),
            h("div", { class: "n" }, `${Math.round(w.daily.temperature_2m_max[i])}° `, h("span", { class: "muted" }, `${Math.round(w.daily.temperature_2m_min[i])}°`)),
            rain != null ? h("div", { class: "small muted" }, `💧 ${rain} %`) : null);
        })),
    );
  } catch {
    card.append(h("div", { class: "error ask" }, T.weatherFail));
  }
  card.append(h("button", { class: "icon-btn", title: T.refresh, onclick: () => renderGrid(true) }, "↻"));
  return card;
}

async function searchCities(name) {
  const u = new URL("https://geocoding-api.open-meteo.com/v1/search");
  u.search = new URLSearchParams({ name, count: "6", language: FR ? "fr" : "en", format: "json" });
  const r = await fetch(u);
  const j = await r.json();
  return (j.results || []).map((p) => ({
    name: p.name,
    detail: [p.admin1, p.country].filter(Boolean).join(", "),
    lat: p.latitude,
    lon: p.longitude,
  }));
}

function locate() {
  return new Promise((resolve) => {
    navigator.geolocation.getCurrentPosition(
      async (pos) => {
        const { latitude: lat, longitude: lon } = pos.coords;
        settings.place = { name: T.here, lat, lon };
        await save();
        resolve();
      },
      () => resolve(),
      { timeout: 10000 },
    );
  });
}

// ——— Shortcuts ———

// Item `i` of `list` dragged onto another one: put in its place (the others move along), then `done`.
let dragged = null;
function sortable(el, list, i, done) {
  el.draggable = true;
  el.addEventListener("dragstart", (e) => {
    dragged = { list, i };
    e.dataTransfer.effectAllowed = "move";
    el.classList.add("dragging");
  });
  el.addEventListener("dragend", () => {
    dragged = null;
    el.classList.remove("dragging");
    document.querySelectorAll(".drop-on").forEach((x) => x.classList.remove("drop-on"));
  });
  el.addEventListener("dragover", (e) => {
    if (dragged?.list !== list || dragged.i === i) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    el.classList.add("drop-on");
  });
  el.addEventListener("dragleave", (e) => {
    if (!el.contains(e.relatedTarget)) el.classList.remove("drop-on");
  });
  el.addEventListener("drop", (e) => {
    if (dragged?.list !== list) return;
    e.preventDefault();
    const from = dragged.i;
    dragged = null;
    if (from === i) return;
    const [item] = list.splice(from, 1);
    list.splice(i, 0, item);
    done();
  });
  return el;
}

async function linksMoved() {
  await save();
  renderGrid();
  if (!document.getElementById("drawer").hidden) renderDrawer();
}

function linksRow() {
  const tile = (icon, name) => [h("span", { class: "icon glass" }, icon), h("span", { class: "name" }, name)];
  if (!settings.links.length) {
    return h("div", { class: "links" }, h("button", { class: "tile", title: T.addLink, onclick: () => openDrawer("links") }, tile("+", T.add)));
  }
  return h("nav", { class: "links" },
    settings.links.map((l, i) => sortable(h("a", { class: "tile", href: l.url, title: l.url }, tile(siteIcon(l.url, 28), l.name || new URL(l.url).hostname)), settings.links, i, linksMoved)));
}

// ——— Feeds ———

function text(el, selector) {
  return el.querySelector(selector)?.textContent?.trim() || "";
}

function parseFeed(xml, base) {
  const doc = new DOMParser().parseFromString(xml, "text/xml");
  if (doc.querySelector("parsererror")) return null;
  const root = doc.documentElement;
  const atom = root.localName === "feed";
  if (!atom && root.localName !== "rss" && root.localName !== "RDF") return null;
  const title = atom ? text(root, ":scope > title") : text(root, "channel > title");
  const nodes = [...doc.getElementsByTagName(atom ? "entry" : "item")];
  const items = nodes.map((n) => {
    let link = "";
    if (atom) {
      const links = [...n.getElementsByTagName("link")];
      const l = links.find((x) => (x.getAttribute("rel") || "alternate") === "alternate") || links[0];
      link = l?.getAttribute("href") || "";
    } else {
      link = text(n, "link") || n.querySelector("guid[isPermaLink='true'], guid:not([isPermaLink])")?.textContent?.trim() || "";
    }
    const date =
      n.getElementsByTagName("pubDate")[0]?.textContent ||
      n.getElementsByTagName("published")[0]?.textContent ||
      n.getElementsByTagName("updated")[0]?.textContent ||
      n.getElementsByTagNameNS("*", "date")[0]?.textContent ||
      "";
    const time = Date.parse(date.trim());
    let href = "";
    try {
      href = link ? new URL(link.trim(), base).toString() : "";
    } catch {}
    return { t: (n.getElementsByTagName("title")[0]?.textContent || "").trim(), l: href, d: Number.isNaN(time) ? 0 : time };
  });
  return { title, items: items.filter((i) => i.t && /^https?:/.test(i.l)).slice(0, 30) };
}

async function grant(url) {
  const origin = `${new URL(url).origin}/*`;
  if (await chrome.permissions.contains({ origins: [origin] })) return true;
  return chrome.permissions.request({ origins: [origin] });
}

async function fetchFeed(url, force) {
  return cached(
    `feed:${url}`,
    FEED_TTL,
    async () => {
      const r = await fetch(url, { cache: "no-cache" });
      if (!r.ok) throw new Error(r.status);
      const feed = parseFeed(await r.text(), url);
      if (!feed) throw new Error("not a feed");
      return feed;
    },
    force,
  );
}

// A feed's address, from what was typed: the feed itself, or a site naming its feed in its page.
async function discover(url) {
  const r = await fetch(url, { cache: "no-cache" });
  if (!r.ok) throw new Error(T.feedFail);
  const body = await r.text();
  const feed = parseFeed(body, r.url);
  if (feed) return { url: r.url, title: feed.title };
  const page = new DOMParser().parseFromString(body, "text/html");
  const link = page.querySelector('link[rel="alternate"][type="application/rss+xml"], link[rel="alternate"][type="application/atom+xml"]');
  if (!link) throw new Error(T.notFeed);
  const found = new URL(link.getAttribute("href"), r.url).toString();
  if (!(await grant(found))) throw new Error(T.denied);
  const again = parseFeed(await (await fetch(found)).text(), found);
  if (!again) throw new Error(T.notFeed);
  return { url: found, title: again.title || link.getAttribute("title") || "" };
}

async function addFeed(input, status) {
  const url = normalizeUrl(input);
  if (!url) return;
  status.className = "muted small";
  status.textContent = T.adding;
  try {
    if (!(await grant(url))) throw new Error(T.denied);
    const feed = await discover(url);
    if (!settings.feeds.some((f) => f.url === feed.url)) {
      settings.feeds.push({ url: feed.url, title: feed.title || new URL(feed.url).hostname });
      await save();
    }
    status.textContent = "";
    renderDrawer();
    renderGrid();
  } catch (e) {
    status.className = "error";
    status.textContent = e.message && !/^\d+$/.test(e.message) && e.message !== "Failed to fetch" ? e.message : T.feedFail;
  }
}

// A feed's name without its slogan (« Le Monde.fr - Actualités et infos… »), when it is long.
function shortTitle(title) {
  return title.length > 28 ? title.split(/\s+[-–—|]\s+/)[0] || title : title;
}

async function feedCard(feed, force) {
  const home = (() => {
    try {
      return new URL(feed.url).origin;
    } catch {
      return feed.url;
    }
  })();
  const card = h("div", { class: "card glass feed" },
    h("h2", {}, siteIcon(home, 16), h("a", { class: "grow", href: home, title: feed.title || feed.url }, shortTitle(feed.title || home)),
      h("button", { class: "icon-btn refresh", title: T.refresh, onclick: () => renderGrid(true) }, "↻")));
  try {
    const data = await fetchFeed(feed.url, force);
    const items = data.items.slice(0, settings.perFeed);
    card.append(h("ul", {},
      items.map((i) => h("li", { class: lastVisit && i.d > lastVisit ? "new" : null },
        h("a", { href: i.l, title: i.t }, h("div", { class: "t" }, i.t), i.d ? h("div", { class: "d", "data-time": i.d }) : null)))));
  } catch {
    // The site not allowed on this browser (settings brought back): asked on a click.
    const allowed = await chrome.permissions.contains({ origins: [`${home}/*`] }).catch(() => true);
    card.append(h("div", { class: "error" }, allowed ? T.feedFail : T.feedAllow));
    if (!allowed) {
      card.append(h("button", { class: "btn", style: "margin-top:8px", onclick: async () => (await grant(feed.url).catch(() => false)) && renderGrid(true) }, T.allow));
    }
  }
  return card;
}

// ——— The grid ———

// How many feeds side by side: as many as fit, on rows as even as can be (four: two and two).
const FEED_MIN = 340;
const FEED_GAP = 18;
function layoutFeeds() {
  const box = document.querySelector("#grid .feeds");
  if (!box) return;
  const fit = Math.max(1, Math.floor((box.clientWidth + FEED_GAP) / (FEED_MIN + FEED_GAP)));
  const count = box.children.length;
  box.style.setProperty("--cols", Math.ceil(count / Math.ceil(count / fit)));
}

// How long ago each article came out, written again as time goes by.
function writeAges() {
  for (const el of document.querySelectorAll("#grid [data-time]")) {
    const text = ago(Number(el.dataset.time));
    if (el.textContent !== text) el.textContent = text;
  }
}

// The tab left open kept up to date: at each minute, and when it is come back to (nothing while it is
// hidden). What was fetched is kept a while (FEED_TTL, WEATHER_TTL): most looks ask nothing to the sites.
const LOOK_AGAIN = 5 * 60 * 1000;
function keepFresh() {
  if (document.hidden) return;
  writeAges();
  if (Date.now() - gridAt >= LOOK_AGAIN) renderGrid();
}

let gridRun = 0;
let gridAt = 0;
let gridHtml = "";
async function renderGrid(force = false) {
  const run = ++gridRun;
  gridAt = Date.now();
  const order = settings.blocks.filter((b) => GRID_BLOCKS.includes(b.id) && b.on !== false).map((b) => b.id);
  const parts = order.map((id) => {
    if (id === "weather") return weatherCard(force);
    if (id === "links") return linksRow();
    if (!settings.feeds.length) {
      return h("div", { class: "card glass weather" }, h("div", { class: "muted ask" }, T.feedsEmpty),
        h("button", { class: "btn", onclick: () => openDrawer("feeds") }, T.addFeed));
    }
    return Promise.all(settings.feeds.map((f) => feedCard(f, force))).then((cards) => h("div", { class: "feeds" }, cards));
  });
  const blocks = await Promise.all(parts);
  if (run !== gridRun) return;
  // Nothing new: left as it is, under the pointer.
  const html = blocks.map((b) => b.outerHTML).join("");
  if (html === gridHtml) return;
  gridHtml = html;
  document.getElementById("grid").replaceChildren(...blocks);
  writeAges();
  layoutFeeds();
}

// ——— Settings ———

let drawerFocus = null;
let backupMessage = { cls: "small", text: "" };
function openDrawer(section) {
  drawerFocus = section || null;
  document.getElementById("drawer").hidden = false;
  renderDrawer();
}
function closeDrawer() {
  backupMessage = { cls: "small", text: "" };
  document.getElementById("drawer").hidden = true;
}

function renderDrawer() {
  const d = document.getElementById("drawer");
  const changed = async (fn) => {
    fn();
    await save();
    applyLook();
    renderHero();
    renderSearch();
    renderDrawer();
    renderGrid();
  };
  const name = h("input", { value: settings.name, placeholder: T.you, onchange: (e) => changed(() => (settings.name = e.target.value.trim())) });

  // Blocks: shown or not, and the grid's order.
  const label = { clock: T.clock, search: T.searchBlock, weather: T.weather, links: T.links, feeds: T.feeds };
  const move = (id, by) => changed(() => {
    const grid = settings.blocks.filter((b) => GRID_BLOCKS.includes(b.id));
    const i = grid.findIndex((b) => b.id === id);
    const j = i + by;
    if (j < 0 || j >= grid.length) return;
    [grid[i], grid[j]] = [grid[j], grid[i]];
    settings.blocks = [...settings.blocks.filter((b) => !GRID_BLOCKS.includes(b.id)), ...grid];
  });
  const blocks = h("div", { class: "rows" },
    settings.blocks.map((b) => h("div", {},
      h("label", {}, h("input", { type: "checkbox", checked: b.on !== false, onchange: (e) => changed(() => (b.on = e.target.checked)) }), label[b.id]),
      GRID_BLOCKS.includes(b.id) ? [
        h("button", { class: "icon-btn", title: T.up, onclick: () => move(b.id, -1) }, "↑"),
        h("button", { class: "icon-btn", title: T.down, onclick: () => move(b.id, 1) }, "↓"),
      ] : null)));

  // Weather: the city.
  const cityInput = h("input", { placeholder: T.cityAsk, value: "" });
  const choices = h("div", { class: "choices" });
  const findCity = async () => {
    const q = cityInput.value.trim();
    if (!q) return;
    const found = await searchCities(q).catch(() => []);
    choices.replaceChildren(...(found.length
      ? found.map((p) => h("button", { onclick: () => changed(() => (settings.place = { name: p.name, lat: p.lat, lon: p.lon })) }, p.name, h("span", { class: "muted small" }, ` ${p.detail}`)))
      : [h("div", { class: "muted small" }, T.noCity)]));
  };
  cityInput.addEventListener("keydown", (e) => e.key === "Enter" && findCity());
  const weather = h("div", {},
    settings.place ? h("div", { class: "rows" }, h("div", {}, h("span", { class: "grow" }, settings.place.name),
      h("button", { class: "icon-btn", title: T.remove, onclick: () => changed(() => (settings.place = null)) }, "×"))) : null,
    h("div", { class: "field" }, cityInput, h("button", { class: "btn", onclick: findCity }, T.find)),
    choices,
    h("button", { class: "btn", onclick: () => locate().then(() => changed(() => {})) }, `📍 ${T.here}`));

  // Shortcuts.
  const linkName = h("input", { placeholder: T.linkName, style: "flex:0.7" });
  const linkUrl = h("input", { placeholder: T.linkUrl });
  const addLink = () => {
    const url = normalizeUrl(linkUrl.value);
    if (!url) return;
    changed(() => settings.links.push({ name: linkName.value.trim() || new URL(url).hostname.replace(/^www\./, ""), url }));
  };
  linkUrl.addEventListener("keydown", (e) => e.key === "Enter" && addLink());
  // The name proposed as the address is typed (while not typed itself): from the address at once, then
  // the site's own name when its pages may already be read (no permission asked for that).
  let proposed = "";
  let asked = 0;
  const propose = (name) => {
    if (linkName.value.trim() && linkName.value !== proposed) return;
    linkName.value = proposed = name;
  };
  linkName.addEventListener("input", () => (proposed = ""));
  linkUrl.addEventListener("input", () => {
    const url = normalizeUrl(linkUrl.value);
    const guess = url && /\.[a-z]{2,}$/i.test(new URL(url).hostname) ? nameFromHost(url) : "";
    propose(guess);
    const n = ++asked;
    clearTimeout(linkUrl.wait);
    if (guess) linkUrl.wait = setTimeout(async () => {
      const title = await siteName(url);
      if (title && n === asked) propose(title);
    }, 500);
  });
  const moveIn = (list, i, by) => changed(() => {
    const j = i + by;
    if (j >= 0 && j < list.length) [list[i], list[j]] = [list[j], list[i]];
  });
  const links = h("div", {},
    h("div", { class: "rows" }, settings.links.map((l, i) => sortable(h("div", { class: "sortable" },
      siteIcon(l.url, 16),
      h("span", { class: "grow", title: l.url }, l.name),
      h("button", { class: "icon-btn", title: T.up, onclick: () => moveIn(settings.links, i, -1) }, "↑"),
      h("button", { class: "icon-btn", title: T.remove, onclick: () => changed(() => settings.links.splice(i, 1)) }, "×")), settings.links, i, linksMoved))),
    h("div", { class: "field" }, linkName, linkUrl),
    h("button", { class: "btn main", onclick: addLink }, T.add));

  // Feeds.
  const feedUrl = h("input", { placeholder: T.feedUrl });
  const status = h("div", { class: "small" });
  feedUrl.addEventListener("keydown", (e) => e.key === "Enter" && addFeed(feedUrl.value, status));
  const suggested = SUGGESTED_FEEDS.filter((s) => !settings.feeds.some((f) => f.url === s.url));
  const feeds = h("div", {},
    h("div", { class: "rows" }, settings.feeds.map((f, i) => h("div", {},
      siteIcon(f.url, 16),
      h("span", { class: "grow", title: f.url }, f.title),
      h("button", { class: "icon-btn", title: T.up, onclick: () => moveIn(settings.feeds, i, -1) }, "↑"),
      h("button", { class: "icon-btn", title: T.remove, onclick: () => changed(() => settings.feeds.splice(i, 1)) }, "×")))),
    h("div", { class: "field" }, feedUrl, h("button", { class: "btn main", onclick: () => addFeed(feedUrl.value, status) }, T.add)),
    status,
    suggested.length ? h("div", { class: "small muted", style: "margin-top:10px" }, T.suggestions) : null,
    h("div", { class: "rows" }, suggested.map((s) => h("div", {},
      h("span", { class: "grow" }, s.title), h("button", { class: "icon-btn", onclick: () => addFeed(s.url, status) }, "+")))),
    h("div", { class: "field", style: "align-items:center;margin-top:12px" }, h("span", { class: "grow" }, T.perFeed),
      h("select", { style: "flex:0 0 80px", onchange: (e) => changed(() => (settings.perFeed = Number(e.target.value))) },
        [3, 4, 5, 6, 8, 10, 15].map((n) => h("option", { value: n, selected: n === settings.perFeed }, n)))));

  // Backup: the settings in a file, and back.
  const backupStatus = h("div", { class: backupMessage.cls, style: "margin-top:8px" }, backupMessage.text);
  const tell = (cls, text) => {
    backupMessage = { cls, text };
    backupStatus.className = cls;
    backupStatus.textContent = text;
  };
  const exportSettings = () => {
    const file = new Blob([JSON.stringify({ ronnieNewTab: 1, settings }, null, 2)], { type: "application/json" });
    const url = URL.createObjectURL(file);
    h("a", { href: url, download: `ronnie-nouvel-onglet-${new Date().toISOString().slice(0, 10)}.json` }).click();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  };
  const picker = h("input", { type: "file", accept: "application/json,.json", style: "display:none" });
  picker.addEventListener("change", async () => {
    const file = picker.files && picker.files[0];
    picker.value = "";
    if (!file) return;
    try {
      const data = JSON.parse(await file.text());
      const got = data && data.ronnieNewTab && data.settings;
      if (!got || typeof got !== "object" || !Array.isArray(got.blocks || []) || !Array.isArray(got.links || []) || !Array.isArray(got.feeds || [])) throw new Error();
      const links = (got.links || []).filter((l) => l && normalizeUrl(String(l.url || ""))).map((l) => ({ name: String(l.name || ""), url: normalizeUrl(String(l.url)) }));
      const feeds = (got.feeds || []).filter((f) => f && normalizeUrl(String(f.url || ""))).map((f) => ({ title: String(f.title || ""), url: normalizeUrl(String(f.url)) }));
      const place = got.place && Number.isFinite(got.place.lat) && Number.isFinite(got.place.lon) ? { name: String(got.place.name || ""), lat: got.place.lat, lon: got.place.lon } : null;
      const blocks = DEFAULTS.blocks.map((b) => ({ ...b, ...((got.blocks || []).find((x) => x && x.id === b.id) || {}) }));
      const order = (got.blocks || []).map((b) => b && b.id);
      blocks.sort((a, b) => (order.indexOf(a.id) + 1 || 99) - (order.indexOf(b.id) + 1 || 99));
      // The feeds' sites asked again (each one's permission, on this browser).
      for (const f of feeds) await grant(f.url).catch(() => false);
      await changed(() => {
        settings = complete({ name: String(got.name || ""), place, links, feeds, blocks, perFeed: Number(got.perFeed) || DEFAULTS.perFeed, layout: got.layout });
      });
      tell("muted small", T.imported);
    } catch {
      tell("error", T.importFail);
    }
  });
  const backup = h("div", {},
    h("div", { class: "muted small", style: "margin-bottom:8px" }, T.backupNote),
    h("div", { style: "display:flex;gap:8px" },
      h("button", { class: "btn", onclick: exportSettings }, T.exportIt),
      h("button", { class: "btn", onclick: () => picker.click() }, T.importIt)),
    picker,
    backupStatus);

  const section = (id, title, ...content) => h("section", { id: `s-${id}` }, h("h3", {}, title), ...content);
  d.replaceChildren(
    h("h1", {}, h("span", {}, T.settings), h("button", { class: "icon-btn", title: T.close, onclick: closeDrawer, style: "font-size:20px" }, "×")),
    section("blocks", T.blocks, blocks),
    section("you", T.you, h("div", { class: "field" }, name)),
    section("weather", `${T.weather} · ${T.city}`, weather),
    section("links", T.links, links),
    section("feeds", T.feeds, feeds),
    section("backup", T.backup, backup),
  );
  if (drawerFocus) {
    d.querySelector(`#s-${drawerFocus}`)?.scrollIntoView({ block: "start" });
    d.querySelector(`#s-${drawerFocus} input`)?.focus();
    drawerFocus = null;
  }
}

// ——— Start ———

document.addEventListener("DOMContentLoaded", async () => {
  const gear = document.getElementById("gear");
  gear.append(svg(GEAR));
  gear.title = T.settings;
  gear.addEventListener("click", () => (document.getElementById("drawer").hidden ? openDrawer() : closeDrawer()));
  document.addEventListener("keydown", (e) => e.key === "Escape" && closeDrawer());
  document.addEventListener("mousedown", (e) => {
    const d = document.getElementById("drawer");
    if (!d.hidden && !d.contains(e.target) && !gear.contains(e.target)) closeDrawer();
  });

  let stored = (await chrome.storage.sync.get("ntp")).ntp;
  // Lost by the browser (the extension removed, another computer): Ronnie's copy.
  if (!stored) {
    stored = await fromRonnie();
    if (stored) await chrome.storage.sync.set({ ntp: stored });
  }
  if (stored) {
    settings = complete(stored);
    localStorage.setItem("settings", JSON.stringify(settings));
  }
  const visits = await chrome.storage.local.get("visit");
  lastVisit = visits.visit || 0;
  // A visit: the articles newer than the one before are marked, until the next tab after a few minutes.
  if (Date.now() - lastVisit > 5 * 60 * 1000) chrome.storage.local.set({ visit: Date.now() });

  applyLook();
  renderHero();
  renderSearch();
  renderGrid();
  new ResizeObserver(layoutFeeds).observe(document.getElementById("grid"));
  readLook();
  if (stored) giveRonnie();
  setInterval(renderHero, 1000);
  setInterval(keepFresh, 60 * 1000);
  document.addEventListener("visibilitychange", keepFresh);
  // Ronnie's theme changed while the tab is open.
  setInterval(readLook, 5000);
  document.getElementById("search").querySelector("input")?.focus();

  // Set in another tab, or on another computer.
  chrome.storage.onChanged.addListener((changes, area) => {
    if (area !== "sync" || !changes.ntp?.newValue) return;
    if (JSON.stringify(changes.ntp.newValue) === JSON.stringify(settings)) return;
    settings = complete(changes.ntp.newValue);
    localStorage.setItem("settings", JSON.stringify(settings));
    applyLook();
    renderHero();
    renderSearch();
    renderGrid();
    if (!document.getElementById("drawer").hidden) renderDrawer();
  });
});

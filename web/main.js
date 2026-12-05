'use strict';

const REPO = 'n3d06/GIF-Overlay';
const size = (b) => (b < 1048576 ? `${Math.round(b / 1024)} KB` : `${(b / 1048576).toFixed(1)} MB`);

const nodes = document.querySelectorAll('[data-i18n]');
const icon = document.getElementById('icon');
const meta = document.querySelector('meta[name="description"]');
const picker = document.getElementById('lang');

// Keep the English written in the page, so switching back needs no second copy of it.
const english = {
  title: document.title,
  desc: meta.content,
  language: 'Language',
  iconAlt: icon.alt,
  installer: 'installer',
  portable: 'portable',
  licensed: 'MIT licensed',
};
nodes.forEach((n) => { english[n.dataset.i18n] = n.textContent; });

let text = english;
let release = null; // filled in once GitHub answers

function showRelease() {
  const parts = release
    ? [release.tag, release.setup && `${text.installer} ${size(release.setup)}`, release.zip && `${text.portable} ${size(release.zip)}`]
    : [];
  document.getElementById('release').textContent =
    [...parts, 'Windows 10 / 11', text.licensed].filter(Boolean).join(' · ');
}

function setLanguage(code) {
  text = TRANSLATIONS[code] || english;
  document.documentElement.lang = TRANSLATIONS[code] ? code : 'en';
  picker.value = document.documentElement.lang;
  picker.setAttribute('aria-label', text.language);
  document.title = text.title;
  meta.content = text.desc;
  icon.alt = text.iconAlt;
  nodes.forEach((n) => { n.textContent = text[n.dataset.i18n]; });
  showRelease();
}

// A saved choice wins, then the first browser language we have, then English.
function startLanguage() {
  try {
    const saved = localStorage.getItem('lang');
    if (saved) return saved;
  } catch { /* storage blocked */ }
  for (const wanted of navigator.languages || []) {
    const base = wanted.toLowerCase().split('-')[0];
    if (base === 'en') return 'en';
    const found = Object.keys(TRANSLATIONS).find((c) => c.split('-')[0] === base);
    if (found) return found;
  }
  return 'en';
}

picker.addEventListener('change', () => {
  setLanguage(picker.value);
  try { localStorage.setItem('lang', picker.value); } catch { /* storage blocked */ }
});
setLanguage(startLanguage());

// Point the button at the latest installer and show the version (the static link still works without this)
fetch(`https://api.github.com/repos/${REPO}/releases/latest`)
  .then((r) => (r.ok ? r.json() : Promise.reject()))
  .then((rel) => {
    const files = rel.assets || [];
    const setup = files.find((a) => /setup.*\.exe$/i.test(a.name));
    const zip = files.find((a) => /portable.*\.zip$/i.test(a.name));
    if (setup) document.getElementById('download').href = setup.browser_download_url;
    release = { tag: rel.tag_name, setup: setup && setup.size, zip: zip && zip.size };
    showRelease();
  })
  .catch(() => {});

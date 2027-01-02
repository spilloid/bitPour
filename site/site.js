'use strict';

const byId = id => document.getElementById(id);
const menu = byId('menu');
const nav = byId('nav');
function setMenu(open) {
  nav.classList.toggle('open', open);
  menu.setAttribute('aria-expanded', String(open));
}
menu.addEventListener('click', () => setMenu(!nav.classList.contains('open')));
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) setMenu(false);
});
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && nav.classList.contains('open')) {
    setMenu(false);
    menu.focus();
  }
});
document.addEventListener('focusin', event => {
  if (!nav.contains(event.target) && event.target !== menu) setMenu(false);
});

// A small in-memory example, independent of the native writer. Each bar
// represents 2 KiB. Comparison and digests use the full buffers.
const sample = Uint8Array.from({length: 96 * 1024}, (_, i) => (i * 53 + (i >> 8) * 11 + 37) & 255);
const segmentSize = 2048;
const run = byId('run');
const flip = byId('flip');
const reset = byId('reset');
const receipt = byId('demo-receipt');
const bars = byId('target-bars');
let copy;
for (let index = 0; index < sample.length; index += segmentSize) {
  const bar = document.createElement('i');
  bar.style.height = (38 + sample[index] % 63) + '%';
  byId('source-bars').append(bar);
  bars.append(bar.cloneNode());
}

function show(title, text, result = '') {
  byId('outcome').textContent = title;
  byId('outcome').dataset.result = result;
  byId('explain').textContent = text;
}
async function digest(bytes) {
  const hash = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(hash), x => x.toString(16).padStart(2, '0')).join('');
}
async function verify(damage) {
  run.disabled = flip.disabled = reset.disabled = true;
  if (damage) copy[87] ^= 1;
  else copy = sample.slice();
  bars.classList.remove('blank');
  const offset = sample.findIndex((value, i) => value !== copy[i]);
  for (let i = 0; i < bars.children.length; i++) {
    bars.children[i].classList.toggle('fail', i === Math.floor(offset / segmentSize));
  }
  const matches = offset === -1;
  byId('disk-label').textContent = matches ? 'sample-copy.img' : 'Changed at byte ' + offset;
  const message = matches ? 'All 98,304 bytes match.' : 'First mismatch at byte ' + offset + '.';
  try {
    const [a, b] = await Promise.all([digest(sample), digest(copy)]);
    const title = matches && a === b ? 'Read-back verified' : 'Verification failed';
    show(title, message + (a === b ? ' SHA-256 hashes agree.' : ' SHA-256 hashes differ.'), matches ? 'good' : 'bad');
    byId('receipt').textContent = [
      'bitPour browser demo · 96 KiB', title, message,
      '', 'Source SHA-256', a, '', 'Copy SHA-256', b
    ].join('\n');
    receipt.hidden = false;
  } catch {
    show(matches ? 'Bytes match' : 'Verification failed', message + ' SHA-256 needs a secure browser context.', matches ? 'good' : 'bad');
    receipt.hidden = true;
  } finally {
    run.textContent = matches ? 'Copy again' : 'Repair copy';
    run.disabled = reset.disabled = false;
    flip.disabled = !matches;
  }
}
run.addEventListener('click', () => verify(false));
flip.addEventListener('click', () => verify(true));
reset.addEventListener('click', () => {
  copy = undefined;
  bars.classList.add('blank');
  for (const bar of bars.children) bar.classList.remove('fail');
  byId('disk-label').textContent = 'Empty';
  show('Ready to copy', 'The sample has 98,304 bytes.');
  receipt.open = false;
  receipt.hidden = true;
  byId('receipt').textContent = '';
  run.textContent = 'Copy & verify';
  flip.disabled = true;
});

// Each link still opens the full capture without JavaScript.
const shot = byId('shot');
const captions = {
  review: [shot.alt, byId('shot-description').textContent],
  verified: ['bitPour showing Read-back verified and a SHA-256 digest',
    'After reading back all 96 MiB, bitPour shows the matching hash and offers a copy of the receipt.'],
  mismatch: ['bitPour reporting a failed read-back at byte 87',
    'For this test we deliberately changed one byte in the output. The desktop app caught it at byte 87, just like the browser demo.']
};
const views = document.querySelectorAll('[data-view]');
function selectView(link) {
  const [alt, text] = captions[link.dataset.view];
  for (const item of views) {
    if (item === link) item.setAttribute('aria-current', 'true');
    else item.removeAttribute('aria-current');
  }
  shot.alt = alt;
  byId('full-shot').href = shot.src = link.href;
  byId('shot-description').textContent = text;
}
for (const link of views) {
  link.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    selectView(link);
  });
}
views[0].setAttribute('aria-current', 'true');

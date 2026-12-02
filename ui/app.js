// OneDocs 열람 화면. 문서 읽기와 쪽 그리기는 Rust(src-tauri)가 하고, 여기서는 고르고 보여 준다.
'use strict';

const { invoke } = window.__TAURI__.core;
const dialog = window.__TAURI__.dialog;
const fs = window.__TAURI__.fs;

const $ = (id) => document.getElementById(id);
const pagesBox = $('pages');
const sheet = $('sheet');

/** 지금 문서: { kind, pages: [{width, height}] } */
let current = null;
/** 쪽 그림의 object URL. 화면에서 멀어지면 버린다. */
const urls = new Map();
/** 문서를 새로 열 때마다 오른다. 늦게 온 옛 그림을 버린다. */
let generation = 0;
let zoom = 1;

function status(message) {
  $('status').hidden = !message;
  $('status').textContent = message || '';
}

/** content://…/document/primary%3ADownload%2F이름.hwp 같은 주소에서 파일 이름을 꺼낸다. */
function fileName(path) {
  let text = String(path);
  try { text = decodeURIComponent(text); } catch { /* 그대로 쓴다 */ }
  return text.split(/[\\/:]/).filter(Boolean).pop() || '문서';
}

async function openDocument() {
  let path;
  try {
    // Android의 파일 고르기는 확장자 필터를 MIME 형식으로 바꾸는데, hwp는 형식이 정해져 있지 않아
    // 고를 수 없게 된다. 그래서 필터를 두지 않고, 종류는 내용으로 알아낸다.
    path = await dialog.open({ multiple: false, directory: false });
  } catch (error) {
    return status(`파일을 고르지 못했습니다: ${error}`);
  }
  if (!path) return;
  status('여는 중…');
  try {
    const bytes = await fs.readFile(path);
    const opened = await invoke('open_document', bytes);
    show(opened, fileName(path));
    status('');
  } catch (error) {
    status(`열지 못했습니다: ${error}`);
  }
}

function clear() {
  generation += 1;
  for (const url of urls.values()) URL.revokeObjectURL(url);
  urls.clear();
  pagesBox.replaceChildren();
  sheet.replaceChildren();
  sheet.hidden = true;
}

function show(opened, name) {
  clear();
  current = opened;
  zoom = 1;
  document.documentElement.style.setProperty('--zoom', '1');
  $('welcome').hidden = true;
  $('name').textContent = name;
  $('smaller').hidden = $('larger').hidden = false;
  window.scrollTo(0, 0);

  if (opened.kind === 'docx') {
    // Rust가 글을 이스케이프한 HTML이다.
    sheet.innerHTML = opened.html;
    sheet.hidden = false;
    $('page').textContent = '';
    return;
  }
  opened.pages.forEach((size, index) => {
    const page = document.createElement('div');
    page.className = 'page';
    page.style.aspectRatio = `${size.width} / ${size.height}`;
    page.dataset.index = String(index);
    page.append(document.createElement('img'));
    pagesBox.append(page);
    observer.observe(page);
  });
  updatePageNumber();
}

/** 화면 가까이 온 쪽은 그리고, 멀어진 쪽의 그림은 버린다. */
const observer = new IntersectionObserver((entries) => {
  for (const entry of entries) {
    const page = entry.target;
    if (entry.isIntersecting) draw(page);
    else forget(page);
  }
}, { rootMargin: '150% 0px' });

async function draw(page, force = false) {
  const index = Number(page.dataset.index);
  if (!current || (!force && urls.has(index))) return;
  const size = current.pages[index];
  const scale = (page.clientWidth / size.width) * (window.devicePixelRatio || 1);
  const asked = generation;
  page.dataset.loading = '1';
  try {
    const bytes = await invoke('render_page', { index, scale });
    if (asked !== generation) return;
    const type = current.kind === 'pdf' ? 'image/png' : 'image/svg+xml';
    const url = URL.createObjectURL(new Blob([bytes], { type }));
    const old = urls.get(index);
    urls.set(index, url);
    page.querySelector('img').src = url;
    if (old) URL.revokeObjectURL(old);
  } catch (error) {
    status(`${index + 1}쪽을 그리지 못했습니다: ${error}`);
  } finally {
    delete page.dataset.loading;
  }
}

function forget(page) {
  const index = Number(page.dataset.index);
  const url = urls.get(index);
  if (!url) return;
  urls.delete(index);
  page.querySelector('img').removeAttribute('src');
  URL.revokeObjectURL(url);
}

function updatePageNumber() {
  if (!current || current.kind === 'docx') return;
  const pages = [...pagesBox.children];
  const middle = window.innerHeight / 2;
  const index = pages.findIndex((p) => p.getBoundingClientRect().bottom > middle);
  $('page').textContent = `${Math.max(index, 0) + 1} / ${pages.length}쪽`;
}

let redraw = 0;
function setZoom(next) {
  zoom = Math.min(4, Math.max(0.5, next));
  document.documentElement.style.setProperty('--zoom', String(zoom));
  // 확대가 끝나면 보이는 쪽을 새 크기에 맞게 다시 그린다.
  clearTimeout(redraw);
  redraw = setTimeout(() => {
    for (const page of pagesBox.children) {
      const box = page.getBoundingClientRect();
      if (box.bottom > 0 && box.top < window.innerHeight) draw(page, true);
    }
  }, 250);
}

// 문서 안 링크를 누르면 앱 화면이 그 페이지로 바뀌지 않게 하고 주소만 알려 준다.
sheet.addEventListener('click', (event) => {
  const link = event.target.closest('a');
  if (link) {
    event.preventDefault();
    status(`링크: ${link.href}`);
  }
});

$('open').addEventListener('click', openDocument);
$('open-big').addEventListener('click', openDocument);
$('smaller').addEventListener('click', () => setZoom(zoom / 1.25));
$('larger').addEventListener('click', () => setZoom(zoom * 1.25));
window.addEventListener('scroll', updatePageNumber, { passive: true });

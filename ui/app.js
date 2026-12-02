// OneDocs 화면. 문서 읽기, 쪽 그리기, 저장 파일 만들기는 Rust(src-tauri)가 하고,
// 여기서는 고르고, 보여 주고, PDF 주석과 docx 편집을 받는다.
'use strict';

const { invoke } = window.__TAURI__.core;
const dialog = window.__TAURI__.dialog;

const $ = (id) => document.getElementById(id);
const pagesBox = $('pages');
const sheet = $('sheet');
const SVG = 'http://www.w3.org/2000/svg';

/** 지금 문서: { kind: 'pdf' | 'hwp' | 'docx', pages: [{width, height}], name } */
let current = null;
/** 쪽 그림의 object URL. 화면에서 멀어지면 버린다. */
const urls = new Map();
/** 문서를 새로 열 때마다 오른다. 늦게 온 옛 그림을 버린다. */
let generation = 0;
let zoom = 1;
/** 저장하지 않은 변경이 있는지. */
let dirty = false;

// ---- 공통 ----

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

function stem(name) {
  return name.replace(/\.[^.]+$/, '') || '문서';
}

function setDirty(value) {
  dirty = value;
  $('name').textContent = current ? `${current.name}${dirty ? ' •' : ''}` : '';
}

/** 저장할 곳을 묻는다. 고르지 않으면 null. 파일은 Rust가 그 경로에 직접 쓴다. */
async function chooseTarget(suggested, extension, label) {
  return dialog.save({ defaultPath: suggested, filters: [{ name: label, extensions: [extension] }] });
}

/// 저장하지 않은 변경이 있으면 버려도 되는지 묻는다.
async function confirmDiscard() {
  if (!dirty) return true;
  return dialog.ask('저장하지 않은 변경 사항이 있습니다. 버릴까요?', { title: 'OneDocs', kind: 'warning' });
}

async function openDocument() {
  if (!(await confirmDiscard())) return;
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
    // 경로만 넘기고 Rust가 읽는다(Android의 content:// 주소도 된다).
    const opened = await invoke('open_document', { path: String(path) });
    show({ ...opened, name: fileName(path) });
    status('');
  } catch (error) {
    status(`열지 못했습니다: ${error}`);
  }
}

async function newDocument() {
  if (!(await confirmDiscard())) return;
  show({ kind: 'docx', pages: [], html: '<p><br></p>', name: '새 문서.docx', fresh: true });
  sheet.focus();
}

function clear() {
  generation += 1;
  for (const url of urls.values()) URL.revokeObjectURL(url);
  urls.clear();
  pagesBox.replaceChildren();
  sheet.replaceChildren();
  sheet.hidden = true;
  sheet.contentEditable = 'false';
  marks = [];
  undoStack.length = 0;
  setAnnotating(false);
  hideEntry();
}

function show(opened) {
  clear();
  current = opened;
  zoom = 1;
  document.documentElement.style.setProperty('--zoom', '1');
  $('welcome').hidden = true;
  $('smaller').hidden = $('larger').hidden = false;
  $('annotate').hidden = opened.kind !== 'pdf';
  $('save').hidden = opened.kind !== 'docx';
  $('docx-tools').hidden = opened.kind !== 'docx';
  setDirty(false);
  window.scrollTo(0, 0);

  if (opened.kind === 'docx') {
    // Rust가 글을 이스케이프한 HTML이다. 바로 고칠 수 있게 한다.
    sheet.innerHTML = opened.html;
    sheet.hidden = false;
    sheet.contentEditable = 'true';
    document.execCommand('styleWithCSS', false, true);
    $('page').textContent = '';
    if (!opened.fresh) status('docx를 고쳐 저장하면 화면에 보이는 내용(글, 표, 그림)만 남습니다');
    return;
  }
  opened.pages.forEach((size, index) => {
    const page = document.createElement('div');
    page.className = 'page';
    page.style.aspectRatio = `${size.width} / ${size.height}`;
    page.dataset.index = String(index);
    const overlay = document.createElementNS(SVG, 'svg');
    overlay.setAttribute('viewBox', `0 0 ${size.width} ${size.height}`);
    overlay.setAttribute('preserveAspectRatio', 'none');
    page.append(document.createElement('img'), overlay);
    pagesBox.append(page);
    observer.observe(page);
  });
  updatePageNumber();
}

// ---- 쪽 그림 ----

/** 화면 가까이 온 쪽은 그리고, 멀어진 쪽의 그림은 버린다. */
const observer = new IntersectionObserver((entries) => {
  for (const entry of entries) {
    if (entry.isIntersecting) draw(entry.target);
    else forget(entry.target);
  }
}, { rootMargin: '150% 0px' });

async function draw(page, force = false) {
  const index = Number(page.dataset.index);
  if (!current || (!force && urls.has(index))) return;
  const size = current.pages[index];
  const scale = (page.clientWidth / size.width) * (window.devicePixelRatio || 1);
  const asked = generation;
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

// ---- PDF 주석 ----

const PEN_COLORS = [0x202020, 0xd32f2f, 0x1d4ed8, 0x15803d, 0xf59e0b];
/** 글상자 글자 크기 (CSS 픽셀, Rust의 12pt와 같다). */
const TEXT_PX = 16;

/** 그린 주석. 좌표는 쪽 왼쪽 위 기준 CSS 픽셀이다.
 *  { kind: 'ink', page, points: [[x, y]], color, width } (width는 pt)
 *  { kind: 'highlight', page, area: [x, y, w, h] }
 *  { kind: 'text', page, at: [x, y], text } */
let marks = [];
/** 되돌리기용 이전 상태들. */
const undoStack = [];
let tool = 'pen';
let pen = { color: PEN_COLORS[0], width: 2.5 };
let annotating = false;
/** 그리는 중인 획이나 영역. */
let drawing = null;
/** 그리는 중인 포인터. */
let drawingPointer = null;
/** 글상자를 놓을 자리. */
let pendingText = null;
/** 손가락으로도 그릴지. 꺼져 있으면 손가락은 확대·이동에 쓴다. */
let fingerDraw = false;
/** S펜(스타일러스)이 화면에 닿아 있는지. 닿아 있는 동안은 화면이 움직이지 않게 한다. */
let penDown = false;
/** S펜을 한 번이라도 썼는지. */
let penSeen = false;

const hex = (color) => `#${color.toString(16).padStart(6, '0')}`;

/** 손가락이 그리기에 쓰일 때만 화면의 기본 터치 동작(이동)을 끈다. */
function updateTouchMode() {
  pagesBox.classList.toggle('annotating', annotating);
  pagesBox.classList.toggle('drawing', annotating && dragTool() && fingerDraw);
  $('finger-draw').classList.toggle('on', fingerDraw);
}

function setAnnotating(on) {
  annotating = on;
  updateTouchMode();
  $('pdf-tools').hidden = !on;
  $('annotate').classList.toggle('on', on);
  $('save').hidden = !(current && (current.kind === 'docx' || (current.kind === 'pdf' && (on || marks.length))));
  if (!on) hideEntry();
}

function setTool(next) {
  tool = next;
  for (const button of document.querySelectorAll('[data-tool]')) {
    button.classList.toggle('on', button.dataset.tool === next);
  }
  updateTouchMode();
  status({ pen: '', highlight: '칠할 부분을 끌어서 지정하세요', text: '글상자를 놓을 곳을 누르세요', erase: '지울 주석을 누르세요' }[next]);
}

let noticeTimer = 0;
/** 잠깐 보였다 사라지는 안내. */
function notice(message) {
  status(message);
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    if ($('status').textContent === message) status('');
  }, 2500);
}

// ---- 손가락 확대·축소 ----
// Android 웹뷰는 기본으로 두 손가락 확대가 꺼져 있어 직접 처리한다.
// 한 손가락 이동(스크롤)은 웹뷰가 하고, 두 손가락은 여기서 쪽 크기를 바꾼다.

let pinch = null;
const gap = (touches) => Math.hypot(touches[0].clientX - touches[1].clientX, touches[0].clientY - touches[1].clientY);

/** 화면의 (x, y)에 있던 내용이 그 자리에 머물도록 확대한다. */
function zoomAround(next, x, y) {
  const before = zoom;
  setZoom(next);
  const ratio = zoom / before;
  if (ratio === 1) return;
  window.scrollTo((window.scrollX + x) * ratio - x, (window.scrollY + y) * ratio - y);
}

document.addEventListener('touchstart', (event) => {
  // S펜이 닿아 있으면 화면이 따라 움직이지 않게 한다.
  if (penDown) return event.preventDefault();
  if (event.touches.length === 2 && current) {
    // 손가락으로 그리던 중이면 그 획은 버리고 확대로 바꾼다.
    if (drawing) {
      const page = drawing.page;
      drawing = null;
      drawingPointer = null;
      paint(page);
    }
    const [a, b] = event.touches;
    pinch = { gap: gap(event.touches), zoom, x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2 };
  }
}, { passive: false });

document.addEventListener('touchmove', (event) => {
  if (penDown) return event.preventDefault();
  if (pinch && event.touches.length === 2) {
    event.preventDefault();
    zoomAround(pinch.zoom * (gap(event.touches) / pinch.gap), pinch.x, pinch.y);
    pinch.zoom = zoom;
    pinch.gap = gap(event.touches);
  }
}, { passive: false });

document.addEventListener('touchend', (event) => {
  if (event.touches.length < 2) pinch = null;
});
document.addEventListener('touchcancel', () => { pinch = null; });

function remember() {
  undoStack.push(JSON.stringify(marks));
  if (undoStack.length > 100) undoStack.shift();
  setDirty(true);
  $('save').hidden = false;
}

function undoMark() {
  if (!undoStack.length) return status('되돌릴 주석이 없습니다');
  marks = JSON.parse(undoStack.pop());
  setDirty(undoStack.length > 0);
  repaintAll();
}

function paint(index) {
  const overlay = pagesBox.children[index]?.querySelector('svg');
  if (!overlay) return;
  overlay.replaceChildren();
  const all = drawing && drawing.page === index ? [...marks, drawing] : marks;
  for (const mark of all.filter((m) => m.page === index)) overlay.append(shape(mark));
}

function repaintAll() {
  for (let index = 0; index < pagesBox.children.length; index += 1) paint(index);
}

function shape(mark) {
  if (mark.kind === 'ink') {
    const line = document.createElementNS(SVG, 'polyline');
    // 점 하나도 보이도록 같은 점을 한 번 더 넣는다.
    const points = mark.points.length === 1 ? [mark.points[0], mark.points[0]] : mark.points;
    line.setAttribute('points', points.map((p) => p.join(',')).join(' '));
    line.setAttribute('fill', 'none');
    line.setAttribute('stroke', hex(mark.color));
    line.setAttribute('stroke-width', String(mark.width * 96 / 72));
    line.setAttribute('stroke-linecap', 'round');
    line.setAttribute('stroke-linejoin', 'round');
    return line;
  }
  if (mark.kind === 'highlight') {
    const [x, y, w, h] = normalized(mark.area);
    const rect = document.createElementNS(SVG, 'rect');
    Object.entries({ x, y, width: w, height: h, fill: '#ffde33', 'fill-opacity': '0.45' })
      .forEach(([k, v]) => rect.setAttribute(k, String(v)));
    rect.style.mixBlendMode = 'multiply';
    return rect;
  }
  const text = document.createElementNS(SVG, 'text');
  text.setAttribute('x', String(mark.at[0] + 3));
  text.setAttribute('y', String(mark.at[1] + TEXT_PX * 1.05 + 3));
  text.setAttribute('font-size', String(TEXT_PX));
  text.setAttribute('fill', '#000');
  text.textContent = mark.text;
  return text;
}

function normalized([x, y, w, h]) {
  return [Math.min(x, x + w), Math.min(y, y + h), Math.abs(w), Math.abs(h)];
}

/** 쪽 위의 손가락(펜, 마우스) 위치를 쪽 좌표로. */
function pagePoint(page, event) {
  const box = page.getBoundingClientRect();
  const size = current.pages[Number(page.dataset.index)];
  return [
    Math.round(((event.clientX - box.left) / box.width) * size.width * 10) / 10,
    Math.round(((event.clientY - box.top) / box.height) * size.height * 10) / 10,
  ];
}

/** 누른 자리에 있는 주석 (위에 있는 것부터). */
function markAt(index, [x, y]) {
  const near = 10;
  for (let i = marks.length - 1; i >= 0; i -= 1) {
    const mark = marks[i];
    if (mark.page !== index) continue;
    if (mark.kind === 'ink' && mark.points.some(([px, py]) => Math.hypot(px - x, py - y) < near + mark.width)) return i;
    if (mark.kind === 'highlight') {
      const [ax, ay, aw, ah] = normalized(mark.area);
      if (x >= ax && x <= ax + aw && y >= ay && y <= ay + ah) return i;
    }
    if (mark.kind === 'text') {
      const lines = mark.text.split('\n');
      const width = Math.max(...lines.map((l) => l.length)) * TEXT_PX * 0.9 + 6;
      const height = lines.length * TEXT_PX * 1.4 + 6;
      if (x >= mark.at[0] && x <= mark.at[0] + width && y >= mark.at[1] && y <= mark.at[1] + height) return i;
    }
  }
  return -1;
}

/** 펜과 형광펜인지 (끌어서 쓰는 도구). */
const dragTool = () => tool === 'pen' || tool === 'highlight';

pagesBox.addEventListener('pointerdown', (event) => {
  if (!annotating || !current || current.kind !== 'pdf') return;
  const page = event.target.closest('.page');
  if (!page) return;
  // 손가락은 확대·이동에 쓴다. "손가락 그리기"를 켜야 손가락으로 그린다.
  if (event.pointerType === 'touch' && dragTool() && !fingerDraw) return;
  if (event.pointerType === 'pen') {
    penDown = true;
    if (!penSeen) {
      penSeen = true;
      notice('S펜으로 그립니다. 손가락으로는 확대하고 움직입니다');
    }
  }
  const index = Number(page.dataset.index);
  const at = pagePoint(page, event);
  if (tool === 'erase') {
    const found = markAt(index, at);
    if (found >= 0) {
      remember();
      marks.splice(found, 1);
      paint(index);
    }
    return;
  }
  if (tool === 'text') {
    pendingText = { page: index, at };
    showEntry();
    return;
  }
  event.preventDefault();
  // 붙잡기에 실패해도 그리기는 계속한다.
  try {
    page.querySelector('svg').setPointerCapture(event.pointerId);
  } catch { /* 그대로 둔다 */ }
  drawing = tool === 'pen'
    ? { kind: 'ink', page: index, points: [at], color: pen.color, width: pen.width }
    : { kind: 'highlight', page: index, area: [at[0], at[1], 0, 0] };
  drawingPointer = event.pointerId;
  paint(index);
});

pagesBox.addEventListener('pointermove', (event) => {
  if (!drawing || event.pointerId !== drawingPointer) return;
  // 펜이 떠 있는 동안(hover)의 움직임은 그리지 않는다.
  if (event.pointerType === 'pen' && event.pressure === 0 && event.buttons === 0) return;
  const page = pagesBox.children[drawing.page];
  const at = pagePoint(page, event);
  if (drawing.kind === 'ink') {
    const last = drawing.points[drawing.points.length - 1];
    // 너무 가까운 점은 건너뛴다.
    if (Math.hypot(at[0] - last[0], at[1] - last[1]) < 1) return;
    drawing.points.push(at);
  } else {
    drawing.area[2] = at[0] - drawing.area[0];
    drawing.area[3] = at[1] - drawing.area[1];
  }
  paint(drawing.page);
});

function finishDrawing(event) {
  if (event?.pointerType === 'pen') penDown = false;
  if (!drawing || (event && event.pointerId !== drawingPointer)) return;
  const done = drawing;
  drawing = null;
  drawingPointer = null;
  const tiny = done.kind === 'highlight' && (Math.abs(done.area[2]) < 3 || Math.abs(done.area[3]) < 3);
  if (!tiny) {
    remember();
    if (done.kind === 'highlight') done.area = normalized(done.area);
    marks.push(done);
  }
  paint(done.page);
}
pagesBox.addEventListener('pointerup', finishDrawing);
pagesBox.addEventListener('pointercancel', finishDrawing);

function showEntry() {
  $('text-entry').hidden = false;
  $('text-input').value = '';
  $('text-input').focus();
}

function hideEntry() {
  $('text-entry').hidden = true;
  pendingText = null;
}

$('text-entry').addEventListener('submit', (event) => {
  event.preventDefault();
  const text = $('text-input').value.trim();
  if (pendingText && text) {
    remember();
    marks.push({ kind: 'text', page: pendingText.page, at: pendingText.at, text });
    paint(pendingText.page);
  }
  hideEntry();
});
$('text-cancel').addEventListener('click', hideEntry);

async function savePdf() {
  if (!marks.length) return status('넣은 주석이 없습니다');
  const path = await chooseTarget(`${stem(current.name)}-주석.pdf`, 'pdf', 'PDF');
  if (!path) return;
  status('저장 중…');
  try {
    await invoke('save_pdf', { path: String(path), marks });
    setDirty(false);
    status('저장했습니다');
  } catch (error) {
    status(`저장하지 못했습니다: ${error}`);
  }
}

// ---- docx 편집 ----

const TEXT_COLORS = ['#202020', '#d32f2f', '#1d4ed8', '#15803d', '#f59e0b'];

function rgbHex(color) {
  const parts = color.match(/\d+(\.\d+)?/g);
  if (!parts || parts.length < 3) return null;
  return parts.slice(0, 3).map((v) => Math.round(Number(v)).toString(16).padStart(2, '0')).join('');
}

const BLOCKS = new Set(['P', 'DIV', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'LI', 'BLOCKQUOTE', 'PRE']);

/** 편집한 내용을 Rust의 docx 모델(문단, 표)로 바꾼다. */
function blocksOf(container) {
  const blocks = [];
  let loose = [];
  const flush = () => {
    if (loose.length) blocks.push(paragraph(container, loose, null));
    loose = [];
  };
  for (const node of container.childNodes) {
    if (node.nodeType === Node.ELEMENT_NODE && node.tagName === 'TABLE') {
      flush();
      blocks.push({
        type: 'table',
        rows: [...node.rows].map((row) => [...row.cells].map((cell) => blocksOf(cell))),
      });
    } else if (node.nodeType === Node.ELEMENT_NODE && (node.tagName === 'UL' || node.tagName === 'OL')) {
      flush();
      for (const item of node.children) {
        const block = paragraph(item, [...item.childNodes], null);
        block.runs.unshift({ text: '• ' });
        blocks.push(block);
      }
    } else if (node.nodeType === Node.ELEMENT_NODE && node.tagName === 'HR') {
      flush();
    } else if (node.nodeType === Node.ELEMENT_NODE && BLOCKS.has(node.tagName)) {
      flush();
      // 문단 안에 표가 들어 있으면(붙여넣기 등) 표를 따로 꺼낸다.
      if (node.querySelector('table')) {
        blocks.push(...blocksOf(node));
      } else {
        blocks.push(paragraph(node, [...node.childNodes], node.tagName));
      }
    } else {
      loose.push(node);
    }
  }
  flush();
  return blocks;
}

function paragraph(element, nodes, tag) {
  const style = { H1: 'h1', H2: 'h2', H3: 'h3', H4: 'h3', H5: 'h3', H6: 'h3' }[tag] || null;
  const computed = getComputedStyle(element);
  let align = computed.textAlign;
  if (align === 'start') align = 'left';
  if (align === 'end') align = 'right';
  const runs = [];
  for (const node of nodes) collectRuns(node, element, computed, runs);
  return { type: 'paragraph', style, align: align === 'left' ? null : align, runs };
}

function collectRuns(node, block, base, runs) {
  if (node.nodeType === Node.TEXT_NODE) {
    const text = node.textContent.replace(/ /g, ' ').replace(/[\r\n]+/g, ' ');
    if (!text) return;
    const parent = node.parentElement;
    const css = getComputedStyle(parent);
    // 밑줄과 취소선은 물려받지 않으므로 문단까지 거슬러 올라가며 본다.
    let underline = false;
    let strike = false;
    for (let at = parent; at && at !== block.parentElement; at = at.parentElement) {
      const line = getComputedStyle(at).textDecorationLine || '';
      underline ||= line.includes('underline');
      strike ||= line.includes('line-through');
      if (at === block) break;
    }
    const size = parseFloat(css.fontSize) / zoom;
    const baseSize = parseFloat(base.fontSize) / zoom;
    const color = rgbHex(css.color);
    runs.push({
      text,
      bold: Number(css.fontWeight) >= 600 && !(Number(base.fontWeight) >= 600),
      italic: css.fontStyle === 'italic',
      underline,
      strike,
      size: Math.abs(size - baseSize) > 0.5 ? Math.round(size * 0.75 * 2) / 2 : null,
      color: color && color !== rgbHex(base.color) ? color : null,
    });
    return;
  }
  if (node.nodeType !== Node.ELEMENT_NODE) return;
  if (node.tagName === 'BR') {
    if (runs.length) runs[runs.length - 1].break = true;
    else runs.push({ text: '', break: true });
    return;
  }
  if (node.tagName === 'IMG') {
    if (node.src.startsWith('data:')) {
      runs.push({ text: '', image: { data: node.src, width: node.width || node.naturalWidth, height: node.height || node.naturalHeight } });
    }
    return;
  }
  for (const child of node.childNodes) collectRuns(child, block, base, runs);
}

async function saveDocx() {
  const suggested = current.fresh ? current.name : `${stem(current.name)}-수정.docx`;
  const path = await chooseTarget(suggested, 'docx', 'Word 문서');
  if (!path) return;
  status('저장 중…');
  try {
    await invoke('save_docx', { path: String(path), blocks: blocksOf(sheet) });
    setDirty(false);
    status('저장했습니다');
  } catch (error) {
    status(`저장하지 못했습니다: ${error}`);
  }
}

sheet.addEventListener('input', () => { if (current?.kind === 'docx') setDirty(true); });

// 도구 단추를 누를 때 편집 화면의 선택이 풀리지 않게 한다.
$('docx-tools').addEventListener('pointerdown', (event) => {
  if (event.target.closest('button')) event.preventDefault();
});
$('docx-tools').addEventListener('click', (event) => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.dataset.command) document.execCommand(button.dataset.command, false, null);
  if (button.dataset.block) document.execCommand('formatBlock', false, `<${button.dataset.block}>`);
  if (button.dataset.color) document.execCommand('foreColor', false, button.dataset.color);
  setDirty(true);
});

// ---- 단추 ----

for (const color of PEN_COLORS) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = `swatch${color === pen.color ? ' on' : ''}`;
  button.style.background = hex(color);
  button.dataset.pen = String(color);
  button.ariaLabel = hex(color);
  $('pen-colors').append(button);
}
for (const color of TEXT_COLORS) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'swatch';
  button.style.background = color;
  button.dataset.color = color;
  button.ariaLabel = color;
  $('text-colors').append(button);
}

$('pdf-tools').addEventListener('click', (event) => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.dataset.tool) setTool(button.dataset.tool);
  if (button.dataset.pen) {
    pen.color = Number(button.dataset.pen);
    for (const b of document.querySelectorAll('[data-pen]')) b.classList.toggle('on', b === button);
    setTool('pen');
  }
  if (button.dataset.width) {
    pen.width = Number(button.dataset.width);
    for (const b of document.querySelectorAll('[data-width]')) b.classList.toggle('on', b === button);
    setTool('pen');
  }
});

$('open').addEventListener('click', openDocument);
$('open-big').addEventListener('click', openDocument);
$('new').addEventListener('click', newDocument);
$('new-big').addEventListener('click', newDocument);
$('smaller').addEventListener('click', () => setZoom(zoom / 1.25));
$('larger').addEventListener('click', () => setZoom(zoom * 1.25));
$('annotate').addEventListener('click', () => { setAnnotating(!annotating); setTool(tool); });
$('mark-undo').addEventListener('click', undoMark);
$('finger-draw').addEventListener('click', () => {
  fingerDraw = !fingerDraw;
  updateTouchMode();
  notice(fingerDraw ? '손가락으로 그립니다' : '손가락으로는 확대하고 움직입니다');
});
$('save').addEventListener('click', () => (current?.kind === 'docx' ? saveDocx() : savePdf()));
window.addEventListener('scroll', updatePageNumber, { passive: true });

// 문서 안 링크를 누르면 앱 화면이 그 페이지로 바뀌지 않게 하고 주소만 알려 준다.
sheet.addEventListener('click', (event) => {
  const link = event.target.closest('a');
  if (link) {
    event.preventDefault();
    status(`링크: ${link.href}`);
  }
});

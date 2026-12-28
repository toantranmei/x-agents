// Bảng thả xuống của Chromium (danh sách chọn, lịch, màu) là một cửa sổ riêng của hệ điều hành, không vẽ được vào
// khung. Ở đây vẽ lại ngay trong trang, nên xem từ máy khác cũng bấm được. Chạy ở thế giới riêng, trang không thấy.
'use strict'
const CSS = `
:host{all:initial;position:fixed;inset:auto;margin:0;padding:0;border:0;background:none;overflow:visible}
.b{box-sizing:border-box;font:13px/1.45 system-ui,sans-serif;color:#1c1c1c;background:#fff;border:1px solid #c9c9c9;border-radius:8px;box-shadow:0 8px 28px rgba(0,0,0,.22);padding:4px;overflow:auto;max-height:inherit;user-select:none}
.o{padding:4px 10px;border-radius:5px;white-space:nowrap;cursor:default;min-height:1.45em}.o.s{font-weight:600}.o.h{background:#2f6fe4;color:#fff}.o.d,.g{opacity:.5}.g{padding:6px 10px 2px;font-weight:600}
.l{display:grid;grid-template-columns:repeat(7,34px);gap:2px;text-align:center}.l div{padding:5px 0;border-radius:5px;cursor:default}.l .n:hover,.t button:hover{background:#e8eefc}.l .s{background:#2f6fe4;color:#fff}.l .m{opacity:.4}.l .w{opacity:.6}
.t{display:flex;align-items:center;gap:4px;padding:4px}.t b{flex:1;text-align:center}.t button,.t input{all:unset;padding:4px 10px;border-radius:5px;cursor:default}.t input{border:1px solid #c9c9c9;flex:1;width:80px;cursor:text}
.c{display:grid;grid-template-columns:repeat(8,26px);gap:4px;padding:4px}.c div{height:26px;border-radius:5px;border:1px solid rgba(0,0,0,.15)}
@media (prefers-color-scheme:dark){.b{color:#eee;background:#2a2a2a;border-color:#4a4a4a}.l .n:hover,.t button:hover{background:#3a4358}}`
let open = null
const close = () => { open?.host.remove(); open = null }
const el = (cls, text) => { const e = document.createElement('div'); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; return e }
const say = (field) => { field.dispatchEvent(new Event('input', { bubbles: true, composed: true })); field.dispatchEvent(new Event('change', { bubbles: true })) }

const place = (field, body, wide) => {
  close()
  const host = document.createElement('div'), root = host.attachShadow({ mode: 'closed' })
  const style = new CSSStyleSheet(); style.replaceSync(CSS); root.adoptedStyleSheets = [style]
  root.append(body)
  const r = field.getBoundingClientRect(), under = innerHeight - r.bottom - 8, over = r.top - 8
  document.documentElement.append(host)
  if (host.showPopover) { host.popover = 'manual'; host.showPopover() } else host.style.zIndex = 2147483647
  const down = under >= Math.min(260, body.scrollHeight) || under >= over
  host.style.maxHeight = body.style.maxHeight = `${Math.max(80, Math.min(420, down ? under : over))}px`
  if (wide) body.style.minWidth = `${r.width}px`
  host.style.left = `${Math.max(4, Math.min(r.left, innerWidth - body.offsetWidth - 4))}px`
  host.style.top = `${down ? r.bottom + 2 : Math.max(4, r.top - body.offsetHeight - 2)}px`
  // Trang không được thấy cú bấm vào bảng này.
  for (const k of ['mousedown', 'mouseup', 'click', 'pointerdown', 'pointerup']) host.addEventListener(k, (e) => e.stopPropagation())
  open = { host, field, key: () => false }
  return open
}

const list = (field) => {
  const body = el('b'), rows = []
  let at = field.selectedIndex, typed = '', last = 0
  const row = (o) => {
    const d = el('o' + (o.selected ? ' s' : '') + (o.disabled || o.parentElement.disabled ? ' d' : ''), o.label || o.text)
    if (!o.hidden) body.append(d)
    if (!d.classList.contains('d')) {
      d.addEventListener('mousemove', () => mark(o.index, false))
      d.addEventListener('mouseup', () => pick(o.index))
    }
    rows[o.index] = d
  }
  for (const c of field.children) if (c.localName === 'optgroup') { body.append(el('g', c.label)); for (const o of c.children) row(o) } else if (c.localName === 'option') row(c)
  const mark = (i, look = true) => { rows[at]?.classList.remove('h'); at = i; rows[i]?.classList.add('h'); if (look) rows[i]?.scrollIntoView({ block: 'nearest' }) }
  const pick = (i) => { close(); if (i !== field.selectedIndex && i >= 0) { field.selectedIndex = i; say(field) } field.focus() }
  const free = (i, by) => { for (let k = i; rows[k]; k += by) if (!rows[k].classList.contains('d') && rows[k].isConnected) return k; return at }
  const o = place(field, body, true)
  mark(at)
  o.key = (e) => {
    const k = e.key
    if (k === 'ArrowDown') mark(free(at + 1, 1)); else if (k === 'ArrowUp') mark(free(at - 1, -1))
    else if (k === 'Home') mark(free(0, 1)); else if (k === 'End') mark(free(rows.length - 1, -1))
    else if (k === 'PageDown') mark(free(Math.min(rows.length - 1, at + 10), -1)); else if (k === 'PageUp') mark(free(Math.max(0, at - 10), 1))
    else if (k === 'Enter' || k === 'Tab' || (k === ' ' && !typed)) pick(at)
    else if (k.length === 1) {
      typed = Date.now() - last > 900 ? k : typed + k; last = Date.now()
      const plain = (s) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/đ/gi, 'd').trim().toLowerCase()
      const i = rows.findIndex((d) => d && !d.classList.contains('d') && plain(d.textContent).startsWith(plain(typed)))
      if (i >= 0) mark(i)
    } else return false
    return true
  }
}

const two = (n) => String(n).padStart(2, '0')
const calendar = (field) => {
  const month = field.type === 'month', time = field.type === 'datetime-local'
  const now = field.value ? new Date(field.value.length === 7 ? field.value + '-01T00:00' : field.value.slice(0, 10) + 'T00:00') : new Date()
  let y = now.getFullYear(), m = now.getMonth()
  const body = el('b'), set = (v) => { close(); field.value = v; say(field); field.focus() }
  const draw = () => {
    body.replaceChildren()
    const top = el('t'), btn = (t, f) => { const b = document.createElement('button'); b.textContent = t; b.addEventListener('click', f); return b }
    const b = document.createElement('b'); b.textContent = month ? y : new Date(y, m).toLocaleDateString(undefined, { month: 'long', year: 'numeric' })
    const go = (by) => { m += month ? by * 12 : by; const d = new Date(y, m); y = d.getFullYear(); m = d.getMonth(); draw() }
    top.append(btn('‹', () => go(-1)), b, btn('›', () => go(1))); body.append(top)
    const grid = el('l'); body.append(grid)
    const ok = (v) => (!field.min || v >= field.min.slice(0, v.length)) && (!field.max || v <= field.max.slice(0, v.length))
    if (month) {
      grid.style.gridTemplateColumns = 'repeat(4,58px)'
      for (let i = 0; i < 12; i++) { const v = `${y}-${two(i + 1)}`, d = el(ok(v) ? 'n' : 'm', new Date(y, i).toLocaleDateString(undefined, { month: 'short' })); if (v === field.value) d.classList.add('s'); if (ok(v)) d.addEventListener('click', () => set(v)); grid.append(d) }
      return
    }
    for (let i = 0; i < 7; i++) grid.append(el('w', new Date(2024, 0, 1 + i).toLocaleDateString(undefined, { weekday: 'narrow' })))
    const first = (new Date(y, m, 1).getDay() + 6) % 7
    for (let i = 0; i < 42; i++) {
      const d = new Date(y, m, 1 - first + i), v = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`
      const c = el((ok(v) ? 'n' : 'm') + (d.getMonth() !== m ? ' m' : '') + (field.value.startsWith(v) ? ' s' : ''), d.getDate())
      if (ok(v)) c.addEventListener('click', () => set(time ? `${v}T${field.value.slice(11) || '00:00'}` : v))
      grid.append(c)
    }
  }
  draw(); place(field, body)
}

const COLORS = '000000 444444 888888 bbbbbb ffffff 7a1f1f d93025 f28b82 b35900 f29900 fdd663 fff3c4 1e5e2a 188038 81c995 ceead6 0b4f6c 1a73e8 8ab4f8 d2e3fc 4a148c 9334e6 c58af9 f3e8fd'.split(' ')
const color = (field) => {
  const body = el('b'), grid = el('c'), top = el('t'), set = (v) => { field.value = v; say(field) }
  for (const c of COLORS) { const d = el(); d.style.background = '#' + c; d.addEventListener('click', () => { close(); set('#' + c); field.focus() }); grid.append(d) }
  const text = document.createElement('input'); text.value = field.value; text.spellcheck = false
  text.addEventListener('input', () => { if (/^#[0-9a-f]{6}$/i.test(text.value)) set(text.value) })
  text.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Enter' || e.key === 'Escape') close() })
  top.append(text); body.append(grid, top); place(field, body)
}

const wants = (e) => {
  const t = e.composedPath()[0]
  if (!(t instanceof Element)) return null
  const field = t.closest('select,input')
  if (!field || field.disabled || field.readOnly) return null
  if (field.localName === 'select') return !field.multiple && field.size < 2 ? () => list(field) : null
  // Lịch chỉ mở khi bấm vào biểu tượng của nó; phần chữ vẫn gõ được.
  if (['date', 'month', 'datetime-local'].includes(field.type)) return e.clientX > field.getBoundingClientRect().right - 30 ? () => calendar(field) : null
  return field.type === 'color' ? () => color(field) : null
}
addEventListener('mousedown', (e) => {
  if (!e.isTrusted || e.button) return
  if (open && e.composedPath().includes(open.host)) return
  const was = open?.field, make = wants(e)
  close()
  // Trang tự xử lý thì để trang làm.
  if (make && !e.defaultPrevented) { const field = e.composedPath()[0].closest('select,input'); e.preventDefault(); field.focus(); if (was !== field) make() }
})
addEventListener('click', (e) => { if (e.isTrusted && !open && wants(e)) e.preventDefault(); else if (e.isTrusted && open && e.composedPath()[0] === open.field) e.preventDefault() }, true)
addEventListener('keydown', (e) => {
  if (!e.isTrusted) return
  if (open) {
    if (e.key === 'Escape') close(); else if (!open.key(e)) return
    e.preventDefault(); e.stopImmediatePropagation(); return
  }
  const f = e.composedPath()[0]
  if (f?.localName === 'select' && !f.multiple && f.size < 2 && (e.key === 'Enter' || e.key === ' ' || (e.altKey && e.key === 'ArrowDown'))) { e.preventDefault(); list(f) }
}, true)
addEventListener('scroll', (e) => { if (open && e.target !== open.host) close() }, true)
addEventListener('blur', () => close()); addEventListener('resize', () => close())

// Trước khi cho trang ngủ, trình duyệt hỏi còn chữ bạn gõ dở không. Nhớ đúng những ô bạn đã gõ: so với giá trị ban đầu
// thì nhiều trang (React) tự sửa cả giá trị đó.
const { ipcRenderer } = require('electron')
const touched = new Set()
addEventListener('input', (e) => { const t = e.isTrusted && e.composedPath()[0]; if (t instanceof HTMLElement) { touched.add(t); if (touched.size > 200) touched.delete(touched.values().next().value) } }, true)
addEventListener('submit', (e) => { for (const t of touched) if (e.target.contains(t)) touched.delete(t) }, true)
ipcRenderer.on('go-do', (e) => {
  const left = (t) => t.isConnected && (t.type === 'checkbox' || t.type === 'radio' || t.localName === 'select' ? true : !!(t.value ?? t.textContent)?.trim())
  e.ports[0].postMessage([...touched].some(left)); e.ports[0].close()
})
// Khung quảng cáo vừa bị chặn: thu lại và cho nó trống, kẻo còn một ô báo lỗi xám.
ipcRenderer.on('cat-khung', (_, url) => {
  for (const f of document.querySelectorAll('iframe')) if (f.src === url && !f.srcdoc) { f.style.setProperty('display', 'none', 'important'); f.srcdoc = ' ' }
})
document.addEventListener('x-agents-khoa', (e) => ipcRenderer.send('khoa', !!e.detail))

// ── Chỉ cho agent: chọn một phần tử, hoặc vẽ lên trang ──
// Vẽ ngay trong trang nên xem từ máy khác cũng dùng được. Trang không nhận được cú bấm nào trong lúc này.
const MARK = `:host{all:initial;position:fixed;inset:0;z-index:2147483647;pointer-events:none}
.v{position:fixed;box-sizing:border-box;border:2px solid #2f6fe4;background:rgba(47,111,228,.12);border-radius:3px;pointer-events:none}
.t{position:fixed;font:12px/18px system-ui,sans-serif;color:#fff;background:#2f6fe4;padding:0 6px;border-radius:4px;white-space:nowrap;max-width:70vw;overflow:hidden;text-overflow:ellipsis}
.n{position:fixed;box-sizing:border-box;border:2px solid #d9480f;border-radius:3px}.n b{position:absolute;left:-2px;top:-20px;font:bold 12px/18px system-ui,sans-serif;color:#fff;background:#d9480f;padding:0 6px;border-radius:4px}
canvas{position:fixed;inset:0;width:100vw;height:100vh;pointer-events:auto;cursor:crosshair}`
let tool = '', shape = 'but', layer = null, marked = [], drawn = [], drag = null
const brief = (s, n) => { s = (s || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s }
const labelOf = (e) => { const said = brief(e.getAttribute('aria-label') || e.alt || e.placeholder || (e.type === 'password' ? '' : e.innerText), 50); return `<${e.localName}>${said ? ` "${said}"` : ''}` }
const selectorOf = (e) => {
  const one = (s) => { try { return e.getRootNode().querySelectorAll(s).length === 1 } catch { return false } }
  const steps = []
  for (let c = e; c && c.nodeType === 1; c = c.parentElement) {
    const test = c.getAttribute('data-testid')
    const self = c.id && !/\d{4,}|:/.test(c.id) ? '#' + window.CSS.escape(c.id) : test ? `[data-testid="${window.CSS.escape(test)}"]` : null
    const same = c.parentElement ? [...c.parentElement.children].filter((x) => x.localName === c.localName) : []
    steps.unshift(self || c.localName + (same.length > 1 ? `:nth-of-type(${same.indexOf(c) + 1})` : ''))
    if (one(steps.join(' > '))) break
    if (self) break
  }
  return steps.join(' > ')
}
const describe = (e) => {
  const css = getComputedStyle(e), look = ['color', 'background-color', 'font-size', 'font-weight', 'padding', 'margin', 'border-radius', 'display']
  const copy = e.cloneNode(false)
  for (const a of [...copy.attributes]) if (a.name === 'value' || a.value.length > 160) copy.setAttribute(a.name, a.name === 'value' ? '' : brief(a.value, 160))
  const r = e.getBoundingClientRect()
  return {
    label: labelOf(e), selector: selectorOf(e), html: brief(copy.outerHTML, 400), words: e.type === 'password' ? '' : brief(e.innerText, 200),
    look: look.map((k) => `${k}: ${css.getPropertyValue(k)}`).filter((l) => !/: (normal|0px|auto|rgba\(0, 0, 0, 0\))$/.test(l)).join('; '),
    box: { x: r.x, y: r.y, width: r.width, height: r.height }, top: window === window.top,
  }
}
const floor = () => {
  if (layer?.host.isConnected) return layer
  const host = document.createElement('div'), root = host.attachShadow({ mode: 'closed' }), style = new CSSStyleSheet()
  style.replaceSync(MARK); root.adoptedStyleSheets = [style]
  document.documentElement.append(host)
  return layer = { host, root }
}
const paint = () => {
  if (!tool && !marked.length) { layer?.host.remove(); layer = null; return }
  const { root } = floor()
  root.querySelectorAll('.n').forEach((d) => d.remove())
  for (const m of marked) {
    if (!m.at?.isConnected) continue
    const r = m.at.getBoundingClientRect(), d = el('n'), b = document.createElement('b')
    b.textContent = m.n; d.append(b)
    if (r.y < 22) b.style.top = '-2px'
    Object.assign(d.style, { left: `${r.x - 3}px`, top: `${r.y - 3}px`, width: `${r.width + 6}px`, height: `${r.height + 6}px` })
    root.append(d)
  }
}
const aimAt = (e) => {
  const { root } = floor()
  root.querySelectorAll('.v,.t').forEach((d) => d.remove())
  if (!e) return
  const r = e.getBoundingClientRect(), v = el('v'), t = el('t', `${labelOf(e)}  ${Math.round(r.width)}×${Math.round(r.height)}`)
  Object.assign(v.style, { left: `${r.x}px`, top: `${r.y}px`, width: `${r.width}px`, height: `${r.height}px` })
  Object.assign(t.style, { left: `${Math.max(0, r.x)}px`, top: `${r.y > 22 ? r.y - 20 : r.bottom + 2}px` })
  root.append(v, t)
}
const redraw = () => {
  const c = layer?.root.querySelector('canvas')
  if (!c) return
  const k = devicePixelRatio, g = c.getContext('2d')
  if (c.width !== innerWidth * k || c.height !== innerHeight * k) { c.width = innerWidth * k; c.height = innerHeight * k }
  g.setTransform(k, 0, 0, k, 0, 0); g.clearRect(0, 0, innerWidth, innerHeight)
  g.strokeStyle = '#e03131'; g.lineWidth = 3; g.lineCap = g.lineJoin = 'round'
  for (const s of drag ? [...drawn, drag] : drawn) {
    const [a, b] = [s.points[0], s.points.at(-1)]
    g.beginPath()
    if (s.shape === 'khung') g.rect(a[0], a[1], b[0] - a[0], b[1] - a[1])
    else if (s.shape === 'mui-ten') {
      const way = Math.atan2(b[1] - a[1], b[0] - a[0])
      g.moveTo(...a); g.lineTo(...b)
      for (const turn of [2.6, -2.6]) { g.moveTo(...b); g.lineTo(b[0] + 14 * Math.cos(way + turn), b[1] + 14 * Math.sin(way + turn)) }
    } else s.points.forEach((p, i) => i ? g.lineTo(...p) : g.moveTo(...p))
    g.stroke()
  }
}
const under = (e) => { const t = e.composedPath()[0]; return t instanceof Element && t !== layer?.host ? t : null }
const steer = (e) => {
  if (!tool || !e.isTrusted) return
  // Chặn `pointerdown` là Chromium thôi gửi luôn các sự kiện chuột đi sau nó.
  if (!e.type.startsWith('pointer')) e.preventDefault()
  e.stopImmediatePropagation()
  if (tool === 'chon') {
    if (e.type === 'mousemove') aimAt(under(e))
    else if (e.type === 'click') {
      const at = under(e)
      if (!at) return
      const said = describe(at)
      aimAt(null); marked.push({ at, n: '' }); ipcRenderer.send('da-chon', said)
    }
    return
  }
  const p = [e.clientX, e.clientY]
  if (e.type === 'mousedown' && !e.button) drag = { shape, points: [p] }
  else if (e.type === 'mousemove' && drag) drag.points.push(p)
  else if (e.type === 'mouseup' && drag) { if (drag.points.length > 1) drawn.push(drag); drag = null } else return
  redraw()
}
for (const k of ['mousemove', 'mousedown', 'mouseup', 'click', 'dblclick', 'auxclick', 'contextmenu', 'pointerdown', 'pointerup', 'pointermove', 'touchstart', 'mouseover', 'mouseout', 'dragstart']) addEventListener(k, steer, { capture: true, passive: false })
addEventListener('keydown', (e) => { if (tool && e.isTrusted && e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); ipcRenderer.send('thoi-chon') } }, true)
addEventListener('scroll', () => { if (marked.length) paint() }, true); addEventListener('resize', () => { if (marked.length) paint(); redraw() })
ipcRenderer.on('chi', (_, how) => {
  if (how.tool !== undefined && how.tool !== tool) {
    tool = how.tool; drag = null
    if (tool !== 've') { drawn = []; layer?.root.querySelector('canvas')?.remove() }
    if (tool !== 'chon' && layer) aimAt(null)
    if (tool === 've' && window === window.top) floor().root.append(document.createElement('canvas'))
  }
  if (how.shape) shape = how.shape
  if (how.undo) drawn.pop()
  // Số do tiến trình chính đặt; khung nào vừa chọn thì nhận số đó.
  if (how.number) for (const m of marked) if (!m.n) m.n = how.number
  if (how.left) marked = marked.filter((m) => !m.n || how.left.includes(m.n))
  paint(); redraw()
})

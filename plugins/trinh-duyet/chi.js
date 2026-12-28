// Những chỗ bạn đã chỉ trên trang cho agent: phần tử, lời dặn, hình. Phần vẽ nằm trong tha.js.
'use strict'
const { ipcMain } = require('electron')
const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')

// Tên component và file nguồn: React và Vue gắn chúng vào phần tử, nhưng chỉ mã của chính trang mới thấy.
const NGUON = (selector) => `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return {}
const names = [], key = Object.keys(e).find((k) => k.startsWith('__reactFiber$')); let file = ''
for (let f = e[key]; f && names.length < 4; f = f.return) { const t = f.type, n = typeof t === 'function' ? t.displayName || t.name : t?.displayName; if (n && n.length > 1) names.push(n); const s = f._debugSource; if (s && !file) file = s.fileName + ':' + s.lineNumber }
for (let v = e.__vueParentComponent; v && names.length < 4; v = v.parent) { const n = v.type.name || v.type.__name; if (n) names.push(n); if (v.type.__file && !file) file = v.type.__file }
return { names: names.reverse().join(' > '), file } })()`

module.exports = ({ home, changed }) => {
  const dir = path.join(home, 'chi')
  const tell = (tab, how) => { try { for (const f of tab.wc.mainFrame.framesInSubtree) f.send('chi', how) } catch {} }
  const shot = async (tab, box) => {
    try {
      const image = await tab.wc.capturePage(box && { x: Math.max(0, Math.round(box.x - 12)), y: Math.max(0, Math.round(box.y - 12)), width: Math.max(1, Math.round(box.width + 24)), height: Math.max(1, Math.round(box.height + 24)) })
      if (image.isEmpty()) return ''
      fs.mkdirSync(dir, { recursive: true })
      // Hình cũ quá một tuần thì không ai cần nữa.
      for (const f of fs.readdirSync(dir)) { const at = path.join(dir, f); if (Date.now() - fs.statSync(at).mtimeMs > 7 * 864e5) fs.unlinkSync(at) }
      const to = path.join(dir, `${crypto.randomBytes(4).toString('hex')}.png`)
      fs.writeFileSync(to, image.toPNG())
      return to
    } catch { return '' }
  }
  const add = (tab, mark) => {
    const marks = tab.marks ||= [], n = Math.max(0, ...marks.map((m) => m.n)) + 1
    marks.push({ note: '', ...mark, n })
    tell(tab, { number: n }); changed()
  }
  const set = (tab, tool) => { tab.tool = tool; tell(tab, { tool }); changed() }
  ipcMain.on('da-chon', async (e, said) => {
    const tab = e.sender.tab
    if (!tab || tab.tool !== 'chon') return
    const from = said.top ? await e.sender.executeJavaScript(NGUON(said.selector)).catch(() => ({})) : {}
    const text = [`selector: ${said.selector}`, from.names && `component: ${from.names}`, from.file && `source: ${from.file}`, `html: ${said.html}`, said.words && `text: ${said.words}`, `style: ${said.look}`, !said.top && `in frame: ${e.senderFrame?.url}`].filter(Boolean).join('\n')
    add(tab, { label: said.label, text, shot: said.top ? await shot(tab, said.box) : '' })
  })
  ipcMain.on('thoi-chon', (e) => { if (e.sender.tab) set(e.sender.tab, '') })
  return {
    // Sang trang khác thì những chỗ đã chỉ không còn đó, nhưng lời dặn thì vẫn đáng giữ.
    moved: (tab) => { if (tab.tool) setTimeout(() => tell(tab, { tool: tab.tool }), 300) },
    mark: async (t, p) => {
      if (p.do === 'tool') set(t, p.tool)
      else if (p.do === 'shape') { t.shape = p.shape; tell(t, { shape: p.shape }); changed() }
      else if (p.do === 'undo') tell(t, { undo: true })
      else if (p.do === 'note') { const m = (t.marks || []).find((m) => m.n === p.n); if (m) m.note = p.text; changed() }
      else if (p.do === 'drawing') { const file = await shot(t); add(t, { label: 'drawing on the page', text: '', shot: file }); set(t, 'chon') }
      else if (p.do === 'drop' || p.do === 'clear') { t.marks = p.do === 'clear' ? [] : (t.marks || []).filter((m) => m.n !== p.n); tell(t, { left: t.marks.map((m) => m.n) }); changed() }
      else if (p.do === 'mine') { t.mine = !!p.on; changed() }
    },
  }
}

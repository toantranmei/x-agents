// Những lúc trang cần người trả lời: hộp thoại, xin quyền, tải file.
'use strict'
const { app, shell } = require('electron')
const fs = require('node:fs')
const path = require('node:path')

const QUYEN = {
  media: 'dùng micro hoặc camera', geolocation: 'biết vị trí của bạn', notifications: 'gửi thông báo',
  'clipboard-read': 'đọc những gì bạn vừa chép', openExternal: 'mở một ứng dụng khác', midi: 'dùng thiết bị âm nhạc',
  'display-capture': 'xem màn hình của bạn', 'storage-access': '', 'top-level-storage-access': '',
}
const CHO_LUON = new Set(['clipboard-sanitized-write', 'fullscreen', 'pointerLock', 'keyboardLock', 'window-management', 'storage-access', 'top-level-storage-access', 'persistent-storage', 'background-sync', 'sensors'])

module.exports = (ses, nho) => {
  const asks = new Map(), files = new Map()
  let next = 1
  const origin = (url) => { try { return new URL(url).origin } catch { return url } }
  const allowed = nho.read('quyen.json', {})
  const self = {
    asks, files, onchange() {}, 
    // Không ai đang xem thì ai trả lời được? `watched` do trang.js đặt.
    watched: () => false,
    // Đang tải file hay còn chờ trả lời thì chưa tắt được.
    busy: () => asks.size > 0 || [...files.values()].some((f) => f.item),
    ask(tab, what, answer) {
      const id = next++
      asks.set(id, { id, tab, ...what, answer })
      self.onchange()
      return id
    },
    answer(id, yes, text) {
      const one = asks.get(id)
      if (!one) return false
      asks.delete(id); one.answer(yes, text); self.onchange()
      return true
    },
    drop(tab) { for (const [id, a] of asks) if (a.tab === tab) { asks.delete(id); a.answer(false) } self.onchange() },
    cancel(id) { files.get(id)?.item?.cancel(); files.delete(id); self.onchange() },
    open(id) { const f = files.get(id); if (f) shell.openPath(f.path) },
    reveal(id) { const f = files.get(id); if (f) shell.showItemInFolder(f.path) },
  }
  const know = (wc, kind, url) => allowed[`${origin(url || wc?.getURL() || '')} ${kind}`]
  ses.setPermissionRequestHandler((wc, kind, done, details) => {
    if (CHO_LUON.has(kind)) return done(true)
    if (wc?.tab?.granted?.has(kind)) return done(true)
    const from = details.requestingUrl || wc.getURL(), old = know(wc, kind, from)
    if (kind !== 'openExternal' && old !== undefined) return done(old)
    if (!QUYEN[kind] || !self.watched()) return done(false)
    const text = kind === 'openExternal' ? `mở: ${String(details.externalURL).slice(0, 200)}` : QUYEN[kind]
    self.ask(wc.tab, { kind: 'quyen', from: origin(from), text }, (yes) => {
      if (kind !== 'openExternal') { allowed[`${origin(from)} ${kind}`] = !!yes; nho.soon('quyen.json', () => allowed) }
      done(!!yes)
    })
  })
  ses.setPermissionCheckHandler((wc, kind, from) => CHO_LUON.has(kind) || !!wc?.tab?.granted?.has(kind) || know(wc, kind, from) === true)

  const free = (dir, name) => {
    const { name: stem, ext } = path.parse(name.replace(/[\\/:*?"<>|\0]/g, '_') || 'tai-ve')
    for (let i = 0; ; i++) { const to = path.join(dir, i ? `${stem} (${i})${ext}` : stem + ext); if (!fs.existsSync(to)) return to }
  }
  ses.on('will-download', (_, item, wc) => {
    const id = next++, to = self.saveTo ? self.saveTo : free(app.getPath('downloads'), item.getFilename())
    self.saveTo = null
    item.setSavePath(to)
    const f = { id, item, name: path.basename(to), path: to, got: 0, total: item.getTotalBytes(), state: 'dang-tai' }
    files.set(id, f)
    for (const [old] of [...files].slice(0, -20)) files.delete(old)
    let told = 0
    item.on('updated', (_, state) => {
      f.got = item.getReceivedBytes(); f.total = item.getTotalBytes(); f.state = state === 'interrupted' ? 'dut' : 'dang-tai'
      if (Date.now() - told > 250) { told = Date.now(); self.onchange() }
    })
    item.once('done', (_, state) => { f.item = null; f.got = item.getReceivedBytes(); f.state = state === 'completed' ? 'xong' : state === 'cancelled' ? 'huy' : 'hong'; self.onchange() })
    self.onchange()
    void wc
  })
  return self
}

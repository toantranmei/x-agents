// Các tab. Mỗi tab là một trang Chromium vẽ vào bộ nhớ, app hiện nó như một tab bình thường cạnh terminal.
'use strict'
const { BrowserWindow, MessageChannelMain, app, ipcMain } = require('electron')
const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const { isLocal } = require('./chan')

const PARTITION = 'persist:x-agents'
// Trang khuất chừng này thì nhả bộ nhớ, giữ lại địa chỉ và lịch sử lùi tới. Trang web khác mở lại là có ngay; trang
// đang phát triển trên máy và trang agent vừa làm thì tải lại là mất chỗ đang thử, nên giữ lâu hơn.
const NGU = Number(process.env.X_AGENTS_WEB_NGU || 10 * 60e3)
const LAU = 6 * NGU
// Quá số trang khuất này thì trang cũ nhất ngủ sớm, và máy sắp hết bộ nhớ thì trang nào khuất cũng vậy.
const SONG = Number(process.env.X_AGENTS_WEB_SONG || 4)
const SOM = NGU / 10
// Hết tab rồi thì chờ thêm chừng này mới tắt hẳn, phòng khi bạn mở lại ngay.
const TAT = Number(process.env.X_AGENTS_WEB_TAT || 60e3)
const TRONG = () => ({ blank: true, url: 'about:blank', entries: [], at: 0 })

// Bộ nhớ còn dùng được, theo cách Chromium tính. `os.freemem` trên Mac không kể phần đệm file nên lúc nào cũng gần 0.
const isTight = () => {
  try {
    const m = process.getSystemMemoryInfo(), mb = (process.platform === 'darwin' ? m.free + m.fileBacked : m.available ?? m.free) / 1024
    return mb < (process.platform === 'darwin' ? 800 : 400)
  } catch { return false }
}

// Đăng nhập bằng tài khoản khác (OAuth): phải là cửa sổ thật, trang mẹ còn chờ nó trả lời.
const isSignIn = (raw) => {
  try {
    const q = new URL(raw).searchParams
    return /^https?:/.test(raw) && !!q.get('client_id')?.trim() && !!q.get('redirect_uri')?.trim() && /^(code|token|id_token|none)(\s+(code|token|id_token))*$/.test(q.get('response_type')?.trim() || '')
  } catch { return false }
}
const isWindow = (features) => /(^|,)\s*(width|height|innerwidth|innerheight|left|top|screenx|screeny)\s*=|(^|,)\s*popup(\s*=\s*(1|yes|true))?\s*(,|$)/i.test(features || '')

module.exports = ({ ses, nho, home, hinh, hoi, chan }) => {
  const tabs = [], shut = []
  let active = null, closing = false, idle = null
  // Cỡ và độ nét của khung gần nhất, cho tab chưa ai xem.
  const last = nho.read('co.json', { width: 1280, height: 800, scale: 1 })
  const on = {}
  const emit = (name, ...args) => on[name]?.(...args)
  // Đang có người xem: app nối thẳng, hoặc máy khác xem qua daemon.
  const seen = (tab) => hinh.watched(tab.id) || !!tab.far
  hoi.watched = () => tabs.some(seen)
  hoi.onchange = () => emit('changed')

  const prefs = (hidden = true) => ({
    partition: PARTITION, preload: path.join(__dirname, 'tha.js'), nodeIntegrationInSubFrames: true, sandbox: true, contextIsolation: true, nodeIntegration: false, spellcheck: false,
    // Agent làm trong tab không ai xem thì đồng hồ của trang vẫn phải chạy đúng.
    backgroundThrottling: false,
    ...(hidden ? { offscreen: { deviceScaleFactor: last.scale } } : {}),
  })
  const box = (tab) => tab.size || tab.look || last

  const all = () => ({ tabs: tabs.map(keep).filter((t) => t.url && t.url !== 'about:blank').map(({ entries, ...t }) => ({ ...t, entries: entries?.map(({ url, title }) => ({ url, title })) })) })
  const save = () => nho.soon('tab.json', all)
  const keep = (tab) => {
    if (tab.asleep) return tab.asleep
    const h = tab.wc.navigationHistory
    return { id: tab.id, place: tab.place, bot: tab.bot, url: tab.url, title: tab.title, icon: tab.icon, at: h.getActiveIndex(), entries: h.getAllEntries().slice(-30).map((e) => ({ url: e.url, title: e.title, pageState: e.pageState })) }
  }

  // Biểu tượng của trang: tải về một lần, app đọc thẳng file.
  const icons = path.join(home, 'icon')
  const icon = async (tab, urls) => {
    for (const url of urls.slice(0, 4)) {
      try {
        const bytes = Buffer.from(await (await (url.startsWith('data:') ? fetch(url) : ses.fetch(url, { signal: AbortSignal.timeout(8000) }))).arrayBuffer())
        if (!bytes.length || bytes.length > 300e3) continue
        const text = bytes.subarray(0, 400).toString('latin1')
        const kind = text.startsWith('\x89PNG') ? 'png' : text.startsWith('\xff\xd8') ? 'jpg' : text.startsWith('GIF8') ? 'gif' : text.slice(8, 12) === 'WEBP' ? 'webp' : text.startsWith('\0\0\x01\0') ? 'ico' : /<svg|<\?xml/i.test(text) ? 'svg' : null
        if (!kind) continue
        const to = path.join(icons, `${crypto.createHash('sha1').update(bytes).digest('hex').slice(0, 20)}.${kind}`)
        fs.mkdirSync(icons, { recursive: true })
        if (!fs.existsSync(to)) fs.writeFileSync(to, bytes)
        return to
      } catch {}
    }
    return ''
  }

  // Việc chung của trang trong tab và cửa sổ đăng nhập.
  const guard = (tab, wc) => {
    wc.setWindowOpenHandler(({ url, postBody, referrer, disposition, features, frameName }) => {
      const now = Date.now()
      // Trang mở quá nhiều cửa sổ một lúc thì chặn bớt.
      tab.opened = (tab.opened || []).filter((t) => now - t < 5000)
      if (tab.opened.length >= 8) return { action: 'deny' }
      tab.opened.push(now)
      // Biểu mẫu gửi sang tab mới: mở bằng đường của mình, vì `heal` có thể phải tải lại mà gửi hai lần thì hỏng việc.
      if (postBody) {
        const made = add({ opener: tab.id, place: tab.place, quiet: disposition === 'background-tab' })
        wake(made).loadURL(url, { httpReferrer: referrer, postData: postBody.data, extraHeaders: `content-type: ${postBody.contentType}${postBody.boundary ? `; boundary=${postBody.boundary}` : ''}` }).catch(() => {})
        return { action: 'deny' }
      }
      // Người dùng bấm thì cửa sổ đăng nhập hiện ra thật, như trình duyệt. Agent bấm thì vẫn là tab, để nó lái được.
      const real = seen(tab) && !tab.agent && (isWindow(features) || isSignIn(url) || (frameName && frameName !== '_blank' && disposition === 'new-window'))
      if (real) return { action: 'allow', overrideBrowserWindowOptions: { show: true, frame: true, center: true, minWidth: 320, minHeight: 240, minimizable: true, fullscreenable: false, autoHideMenuBar: true, title: 'Sign in', webPreferences: prefs(false) }, outlivesOpener: true }
      return { action: 'allow', overrideBrowserWindowOptions: { show: false, frame: false, webPreferences: prefs() }, outlivesOpener: true }
    })
    wc.on('did-create-window', (child, d) => {
      if (!child.webContents.isOffscreen()) return pop(tab, child)
      const init = { opener: tab.id, place: tab.place, quiet: d.disposition === 'background-tab' }
      // Liên kết thường: trang mẹ không giữ gì của trang mới, nên mở hẳn một tab của mình cho lành (xem `heal`).
      if (child.webContents.opener === null && /^https?:/.test(d.url)) {
        child.destroy()
        return void wake(add(init)).loadURL(d.url, { httpReferrer: d.referrer }).catch(() => {})
      }
      const made = add({ ...init, url: d.url, fixed: true }, child)
      heal(made, child)
    })
    wc.on('login', (e, _d, auth, done) => {
      e.preventDefault()
      if (tab.cred) return done(...tab.cred)
      if (!seen(tab)) return done()
      hoi.ask(tab, { kind: 'mat-khau', from: `${auth.host}`, text: auth.realm || '' }, (ok, text) => { if (!ok) return done(); const [user, ...pass] = String(text || '').split('\n'); done(user, pass.join('\n')) })
    })
    wc.on('certificate-error', (e, url, error, _c, done) => {
      const host = new URL(url).hostname
      e.preventDefault()
      // Chứng chỉ tự làm trên chính máy này là chuyện thường khi phát triển web.
      if (/^(localhost|127\.|\[::1\])/.test(host) || trust.has(host)) return done(true)
      if (!seen(tab)) return done(false)
      hoi.ask(tab, { kind: 'chung-chi', from: host, text: error }, (ok) => { if (ok) trust.add(host); done(!!ok) })
    })
  }
  const trust = new Set()

  // Cửa sổ thật do trang mở ra. Tên cửa sổ luôn là địa chỉ thật của trang, để không trang nào giả được trang đăng nhập.
  const pops = new Set()
  const pop = (tab, win) => {
    const wc = win.webContents
    wc.tab = tab; pops.add(win)
    const name = () => { try { const u = new URL(wc.getURL()); win.setTitle(`${u.protocol === 'https:' ? '' : 'Not secure: '}${u.host || 'New window'}`) } catch { win.setTitle('New window') } }
    wc.on('page-title-updated', (e) => { e.preventDefault(); name() }); wc.on('did-navigate', name); name()
    guard(tab, wc)
    // Bình thường chương trình này không có mặt ở Dock; có cửa sổ thật thì mới cần được chọn để gõ phím.
    if (process.platform === 'darwin') { app.setActivationPolicy('accessory'); app.focus({ steal: true }) }
    win.show(); win.focus()
    win.on('closed', () => { pops.delete(win); if (!pops.size && process.platform === 'darwin') app.setActivationPolicy('prohibited') })
  }

  // Electron vẽ cửa sổ do trang mở ra (`window.open`) với cỡ 0, và cỡ chỉ được đặt lại khi trang chuyển hẳn sang tài liệu
  // khác. Trang cùng nguồn thì không tự chuyển nên phải tải lại một lần mới hiện. Nó cũng không vẽ lại khi được bảo,
  // nên phải giữ hình cuối để đưa cho người vừa mở tới xem.
  const heal = (tab, win) => {
    const wc = win.webContents
    let left = 3
    const empty = async () => !win.isDestroyed() && tab.win === win && (await wc.executeJavaScript('innerWidth').catch(() => 1)) === 0
    const again = async () => { if (left && !win.isDestroyed() && /^https?:/.test(wc.getURL()) && await empty()) { left--; wc.reload() } }
    wc.on('did-navigate', again)
    // Trang mẹ tự viết nội dung vào, không có địa chỉ để tải lại: dựng lại từ chính nội dung đó.
    const written = async () => {
      if (win.isDestroyed()) return
      if (/^https?:/.test(wc.getURL())) return again()
      if (!/^(about:blank)?$/.test(wc.getURL()) || wc.isLoading() || !await empty()) return
      const html = await wc.executeJavaScript('document.body?.childNodes.length ? document.documentElement.outerHTML : ""').catch(() => '')
      if (html) wc.loadURL(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`).catch(() => {})
    }
    for (const after of [400, 1500, 4000]) setTimeout(written, after)
  }

  const wire = (tab, win) => {
    const wc = win.webContents
    Object.assign(tab, { win, wc, asleep: null, scale: last.scale })
    wc.tab = tab
    wc.setFrameRate(60)
    // Tab mới do trang mở ra vẫn mang cỡ của trang mẹ.
    win.setContentSize(box(tab).width, box(tab).height)
    paintable(tab)
    wc.on('paint', (_, _vung, image) => {
      if (tab.fixed) tab.image = image
      if (!seen(tab)) return
      const s = tab.scale, whole = image.getSize(1)
      tab.shown = { width: whole.width / s, height: whole.height / s }
      hinh.paint(tab.id, image)
      if (tab.far) emit('picture', tab, image)
    })
    const info = () => { tab.url = wc.getURL() || tab.url; tab.back = wc.navigationHistory.canGoBack(); tab.forward = wc.navigationHistory.canGoForward(); emit('info', tab); save() }
    wc.on('page-title-updated', (_, title) => { tab.title = title; info(); nho.visited(tab.url, title, tab.icon) })
    wc.on('page-favicon-updated', async (_, urls) => { const at = tab.url, found = await icon(tab, urls); if (tab.wc !== wc || new URL(at).origin !== new URL(tab.url).origin) return; tab.icon = found; info(); nho.visited(tab.url, tab.title, found) })
    wc.on('did-start-navigation', (d) => { if (d.isMainFrame && !d.isSameDocument) { tab.error = null; tab.passkey = false; tab.blocked = 0; emit('start', tab) } })
    wc.on('did-navigate', (_, url, code) => { let same = false; try { same = new URL(url).origin === new URL(tab.url).origin } catch {} tab.url = url; tab.title = ''; if (!same) tab.icon = ''; tab.code = code; info(); emit('navigated', tab); nho.visited(url, '') })
    wc.on('did-navigate-in-page', (_, url, main) => { if (main) { tab.url = url; info(); nho.visited(url, wc.getTitle()) } })
    wc.on('did-start-loading', () => { tab.loading = true; emit('loading', tab) })
    wc.on('did-stop-loading', () => { tab.loading = false; tab.title = wc.getTitle() || tab.title; info(); emit('loading', tab) })
    wc.on('did-fail-load', (_, code, name, url, main) => { if (main && code !== -3) { tab.error = { code, name, url }; tab.url = url; info(); emit('failed', tab) } })
    wc.on('console-message', (d) => emit('log', tab, d))
    wc.on('cursor-changed', (_, type) => hinh.tell(tab.id, { cursor: type }))
    wc.on('update-target-url', (_, url) => hinh.tell(tab.id, { over: url }))
    wc.on('context-menu', (_, p) => hinh.tell(tab.id, { menu: { x: p.x, y: p.y, link: p.linkURL, image: p.mediaType === 'image' ? p.srcURL : '', text: p.selectionText.slice(0, 2000), edit: p.isEditable, flags: p.editFlags } }))
    wc.on('found-in-page', (_, r) => hinh.tell(tab.id, { found: { at: r.activeMatchOrdinal, of: r.matches } }))
    wc.on('audio-state-changed', (e) => { tab.audible = e.audible; emit('info', tab) })
    wc.on('zoom-changed', (_, way) => { zoom(tab, way === 'in' ? 1 : -1) })
    wc.on('render-process-gone', (_, d) => {
      if (d.reason === 'clean-exit' || closing) return
      emit('log', tab, { level: 'error', message: `page crashed (${d.reason})` })
      // Dựng lại một lần; sập tiếp ngay thì để người dùng quyết.
      const again = Date.now() - (tab.fell || 0) < 30e3
      tab.fell = Date.now()
      if (again) { tab.error = { code: 0, name: 'This page keeps crashing', url: tab.url }; emit('failed', tab) } else setImmediate(() => { if (!win.isDestroyed()) wc.reload() })
    })
    wc.on('unresponsive', () => { tab.stuck = true; emit('info', tab) })
    wc.on('responsive', () => { tab.stuck = false; emit('info', tab) })
    // Hộp thoại chặn cả trang. Có người xem thì hỏi họ; không thì như cũ: báo tin thì đồng ý, hỏi lại thì từ chối.
    // Electron có sẵn một hộp thoại riêng cũng nghe việc này; bỏ nó, kẻo hiện hai cái cùng lúc.
    wc.removeAllListeners('-run-dialog')
    wc.on('-run-dialog', (info, done) => {
      const yes = info.dialogType === 'alert' || info.dialogType === 'beforeunload'
      const what = { type: info.dialogType, message: String(info.messageText).slice(0, 2000) }
      if (!seen(tab) && !tab.agent) { emit('dialog', tab, what, yes ? 'accepted' : 'dismissed'); return done(yes, info.defaultPromptText || '') }
      emit('dialog', tab, what, 'waiting')
      hoi.ask(tab, { kind: info.dialogType, from: '', text: what.message, value: info.defaultPromptText || '' }, (ok, text) => done(!!ok, text ?? info.defaultPromptText ?? ''))
    })
    wc.on('-cancel-dialogs', () => hoi.drop(tab))
    wc.on('will-prevent-unload', (e) => { if (tab.leaving) e.preventDefault() })
    win.on('closed', () => { if (tab.win === win && !tab.asleep) gone(tab) })
    guard(tab, wc)
  }
  const make = (tab) => new BrowserWindow({ show: false, frame: false, width: box(tab).width, height: box(tab).height, webPreferences: prefs() })
  const paintable = (tab) => {
    if (!tab.wc) return
    if (tab.fixed) {
      if (!seen(tab) || !tab.image) return
      hinh.paint(tab.id, tab.image)
      return tab.far && emit('picture', tab, tab.image)
    }
    if (seen(tab)) { if (!tab.wc.isPainting()) tab.wc.startPainting(); tab.wc.invalidate() } else if (tab.wc.isPainting()) tab.wc.stopPainting()
  }

  const add = (init = {}, win = null) => {
    const tab = { id: `W${crypto.randomBytes(5).toString('hex')}`, place: '', title: '', icon: '', url: 'about:blank', loading: false, used: Date.now(), ...init }
    clearTimeout(idle)
    tabs.push(tab)
    // Trang trống do app tự vẽ, nên chưa cần tới Chromium: có địa chỉ rồi mới dựng (xem `wake`).
    if (win) wire(tab, win); else tab.asleep ??= TRONG()
    emit('created', tab)
    return tab
  }
  const gone = (tab) => {
    const at = tabs.indexOf(tab)
    if (at < 0) return
    if (tab.url && tab.url !== 'about:blank') { shut.push(tab.last || { id: tab.id, place: tab.place, url: tab.url, title: tab.title, entries: [], at: 0 }); if (shut.length > 25) shut.shift() }
    tabs.splice(at, 1); hoi.drop(tab)
    if (active === tab) active = null
    emit('destroyed', tab); save()
    calm()
  }
  // Không còn trang nào sống và không ai đang xem thì tắt cả trình duyệt: riêng nó đã tốn hơn 200 MB. Bấm vào một tab
  // thì daemon mở lại và tab về đúng chỗ cũ.
  const calm = () => {
    clearTimeout(idle)
    const still = () => !closing && !pops.size && !hoi.busy() && tabs.every((t) => !t.wc && !seen(t))
    if (still()) idle = setTimeout(() => { if (still()) self.quit() }, TAT)
  }
  const wake = (tab) => {
    if (!tab.asleep) return tab.wc
    const { entries, at, url, blank } = tab.asleep
    clearTimeout(idle)
    wire(tab, make(tab))
    if (blank) return tab.wc
    if (entries?.length) tab.wc.navigationHistory.restore({ entries, index: Math.max(0, at) }).catch(() => {})
    else tab.wc.loadURL(url).catch(() => {})
    return tab.wc
  }
  const fit = (tab) => {
    if (!tab.wc) return
    // Chuyển sang màn hình có độ nét khác: Chromium không đổi được trên trang đang mở, nên dựng lại trang tại chỗ.
    if (tab.scale !== last.scale && !tab.size) { const old = tab.win; tab.asleep = keep(tab); old.destroy(); return wake(tab) }
    const { width, height } = box(tab), [w, h] = tab.win.getContentSize()
    if (w !== width || h !== height) tab.win.setContentSize(width, height)
  }
  const zoom = (tab, by) => {
    const steps = [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4]
    const now = tab.wc.getZoomFactor(), at = steps.reduce((b, s, i) => Math.abs(s - now) < Math.abs(steps[b] - now) ? i : b, 0)
    tab.wc.setZoomFactor(by ? steps[Math.min(steps.length - 1, Math.max(0, at + by))] : 1)
    tab.zoom = tab.wc.getZoomFactor(); emit('info', tab)
  }

  // Trang khuất lâu thì ngủ. Đang phát tiếng, đang tải, hay có ô đã gõ dở thì thôi.
  const rest = async () => {
    const busy = (t) => seen(t) || !t.wc || t.audible || t.loading || t.agent || t.wc.isDevToolsOpened()
    const kept = (t) => Date.now() - (t.driven || 0) < LAU || isLocal(host(t.url))
    const tight = isTight(), calmed = tabs.filter((t) => !busy(t)).sort((a, b) => b.used - a.used)
    let live = 0
    for (const tab of calmed) {
      const mine = kept(tab), wait = tight ? SOM : mine ? LAU : live++ >= SONG ? SOM : NGU
      if (Date.now() - tab.used < wait || await typed(tab) || busy(tab)) continue
      const win = tab.win
      tab.asleep = keep(tab); tab.wc = tab.win = null; tab.image = null; win.destroy(); emit('slept', tab)
    }
    calm()
  }
  const host = (url) => { try { return new URL(url).hostname } catch { return '' } }
  // Hỏi mọi khung trong trang xem còn chữ bạn gõ dở không (xem tha.js). Khung treo không trả lời thì coi như có.
  const typed = async (tab) => {
    const said = await Promise.all(tab.wc.mainFrame.framesInSubtree.map((f) => new Promise((ok) => {
      const { port1, port2 } = new MessageChannelMain()
      port1.on('message', (e) => { ok(e.data); port1.close() }); port1.start()
      setTimeout(() => { ok(null); try { port1.close() } catch {} }, 1500)
      try { f.postMessage('go-do', null, [port2]) } catch { ok(false) }
    }))).catch(() => [true])
    // Khung không trả lời (chưa nạp xong phần của mình) thì chỉ đáng ngại khi là khung chính.
    return said[0] !== false || said.includes(true)
  }
  setInterval(rest, Math.min(60e3, NGU / 3)).unref()
  chan.onhit = (wc) => { const tab = wc?.tab; if (tab) { tab.blocked = (tab.blocked || 0) + 1; emit('blocked', tab) } }

  ipcMain.on('khoa', (e, on) => { const tab = e.sender.tab; if (tab) { tab.passkey = on; emit('info', tab) } })
  const find = (id) => tabs.find((t) => t.id === id)
  hinh.onviewer = (id, lit) => {
    const tab = find(id)
    if (!tab) return
    tab.used = Date.now()
    if (lit) { active = tab; clearTimeout(idle); if (!tab.asleep?.blank) wake(tab) } else calm()
    paintable(tab); emit('active', tab)
  }
  const self = {
    tabs, on, shut, add, fit, zoom, wake, paintable, rest, find,
    get active() { return active },
    // Mở lại đúng tab này nếu vừa đóng, không thì tab trống mang số đó.
    open({ id, ...init }) {
      const old = id && find(id)
      if (old) return old
      const at = id ? shut.findIndex((s) => s.id === id) : -1
      if (at < 0) return add(id ? { id, ...init } : init)
      const [was] = shut.splice(at, 1)
      return add({ ...init, id, url: was.url, title: was.title, icon: was.icon, asleep: was })
    },
    look(tab, width, height, scale) {
      const wide = Math.max(50, Math.round(width)), high = Math.max(50, Math.round(height))
      tab.look = { width: wide, height: high }
      if (last.width !== wide || last.height !== high || last.scale !== scale) { Object.assign(last, tab.look, { scale }); nho.soon('co.json', () => last) }
      tab.used = Date.now(); fit(tab); paintable(tab)
    },
    close(tab) {
      if (!tab.wc) { tab.last = tab.asleep; return gone(tab) }
      tab.last = keep(tab); tab.leaving = true
      tab.win.destroy()
    },
    restore() {
      for (const t of nho.read('tab.json', { tabs: [] }).tabs) add({ ...(t.id ? { id: t.id } : {}), place: t.place || '', bot: !!t.bot, url: t.url, title: t.title, icon: t.icon || '', quiet: true, asleep: t })
    },
    async quit() { closing = true; nho.write('tab.json', all()); await nho.close(); app.exit(0) },
  }
  return self
}

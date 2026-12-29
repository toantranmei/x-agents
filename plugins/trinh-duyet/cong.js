// Cửa cho daemon: nhận lệnh CDP, trả lời như Chrome. Việc của người dùng (chuột, phím, chuyển trang) làm bằng cách
// thường; chỉ khi agent cần mới gắn bộ điều khiển vào trang, và gỡ ra khi nó xong việc. Nhờ vậy lúc bạn đăng nhập thì
// không có gì đang điều khiển trang.
'use strict'
const fs = require('node:fs')
const net = require('node:net')

const NGHI = 45e3
const KHOA = `(() => { const c = navigator.credentials; if (!c || c.xAgents) return; Object.defineProperty(c, 'xAgents', { value: 1 });
for (const n of ['get', 'create']) { const real = c[n]; c[n] = function (o) { const done = real.call(this, o); if (o?.publicKey && o.mediation !== 'conditional') { const say = (on) => document.dispatchEvent(new CustomEvent('x-agents-khoa', { detail: on })); say(true); done.finally(() => say(false)).catch(() => {}) } return done } } })()`
module.exports = ({ ses, trang, hinh, hoi, nho, chan, home }) => {
  const { tabs, on } = trang
  let out
  const write = (m) => out.write(JSON.stringify(m) + '\0')
  const event = (method, params, sessionId) => write(sessionId ? { method, params, sessionId } : { method, params })
  const info = (t) => ({ targetId: t.id, type: 'page', title: t.title, url: t.url, attached: true, openerId: t.opener })
  // Phần app cần thêm mà CDP không có.
  const more = () => event('XAgents.state', {
    active: trang.active?.id ?? null,
    tabs: tabs.map((t) => ({ id: t.id, icon: t.icon, back: !!t.back, forward: !!t.forward, zoom: t.zoom || 1, audible: !!t.audible, asleep: !!t.asleep && !t.asleep.blank, stuck: !!t.stuck, agent: !!t.agent, place: t.place || '', opener: t.opener || '', quiet: !!t.quiet, muted: !!t.muted, fixed: !!t.fixed, ads: chan.state(t.url), blocked: t.blocked || 0, tool: t.tool || '', shape: t.shape || 'but', marks: t.marks || [], mine: !!t.mine, bot: !!t.bot, led: !!t.driven && Date.now() - t.driven < 36e5, error: t.error ? t.error.name : t.passkey ? 'the page is waiting for a passkey, a person has to do this' : '' })),
    asks: [...hoi.asks.values()].map(({ id, tab, kind, from, text, value }) => ({ id, tab: tab?.id ?? '', kind, from, text, value: value || '' })),
    files: [...hoi.files.values()].map(({ id, name, path, got, total, state }) => ({ id, name, path, got, total, state })),
  })
  let due = false, late = null
  const soon = () => { if (!due) { due = true; setImmediate(() => { due = false; more() }) } }

  Object.assign(on, {
    created: (t) => { event('Target.targetCreated', { targetInfo: info(t) }); event('Target.attachedToTarget', { sessionId: t.id, targetInfo: info(t), waitingForDebugger: false }); more() },
    destroyed: (t) => { event('Target.targetDestroyed', { targetId: t.id }); soon() },
    active: soon, changed: soon, slept: soon, blocked: () => { late ??= setTimeout(() => { late = null; soon() }, 700) },
    info: (t) => { event('Target.targetInfoChanged', { targetInfo: info(t) }); soon() },
    navigated: (t) => (chi.moved(t), event('Page.frameNavigated', { frame: { id: t.id, url: t.url } }, t.id)),
    loading: (t) => { event(t.loading ? 'Page.frameStartedLoading' : 'Page.frameStoppedLoading', { frameId: t.id }, t.id); soon() },
    failed: soon,
    dialog: (t, d, how) => event('XAgents.log', { line: `dialog (${d.type}, ${how}): ${d.message}` }, t.id),
    log: (t, d) => event('XAgents.log', { line: `${d.level === 'info' ? 'log' : d.level}: ${d.message}${d.level === 'error' && d.sourceId ? ` (${d.sourceId}:${d.lineNumber})` : ''}` }, t.id),
    picture: (t, image) => cast.paint(t, image),
  })

  // Hình cho người xem ở máy khác: JPEG theo nhịp báo nhận, như Chrome.
  const cast = {
    on: null, tab: null, busy: 0, n: 0, next: null,
    show(t, p) {
      const old = this.tab
      if (old && old !== t) { old.far = false; trang.paintable(old) }
      this.tab = t; this.on = t && p; this.busy = 0; this.next = null
      if (t) { t.far = true; trang.paintable(t) }
    },
    paint(t, image) { if (!this.on) return; this.next = [t, image]; this.push() },
    push() {
      if (!this.on || !this.next || this.busy >= 1) return
      const [t, image] = this.next; this.next = null
      const { width, height } = image.getSize(1), fit = Math.min(1, this.on.maxWidth / width, this.on.maxHeight / height)
      const small = fit < 0.98 ? image.resize({ width: Math.round(image.getSize().width * fit), quality: 'good' }) : image
      this.busy++
      event('Page.screencastFrame', { data: small.toJPEG(this.on.quality).toString('base64'), sessionId: ++this.n, metadata: { deviceWidth: t.win.getContentSize()[0], deviceHeight: t.win.getContentSize()[1], offsetTop: 0 } }, t.id)
    },
  }

  // ── Bộ điều khiển, chỉ gắn khi cần ──
  // `hold`: agent đã đặt mạng giả, vị trí, máy giả… Gỡ ra là mất hết, nên giữ tới khi nó bảo thôi.
  const leave = (t) => { try { if (!t.hold && t.wc?.debugger.isAttached()) t.wc.debugger.detach() } catch {} }
  const attach = async (t) => {
    const d = t.wc.debugger
    clearTimeout(t.off)
    if (!d.isAttached()) {
      d.attach('1.3')
      await d.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {})
      // Trang đòi passkey thì chỉ người mới làm được. Không báo thì agent ngồi chờ mãi mà không hiểu vì sao.
      await d.sendCommand('Page.enable').catch(() => {})
      await d.sendCommand('Page.addScriptToEvaluateOnNewDocument', { source: KHOA }).catch(() => {})
      d.sendCommand('Runtime.evaluate', { expression: KHOA }).catch(() => {})
    }
    if (!t.agent) { t.agent = true; soon() }
    t.used = t.driven = Date.now()
    t.off = setTimeout(() => { t.agent = false; leave(t); soon() }, NGHI)
    return d
  }
  // Người dùng đang bấm trong khung của trang khác: cần nối vào trang, nhưng không phải agent.
  const quiet = async (t) => {
    const d = t.wc.debugger
    if (!d.isAttached()) d.attach('1.3')
    if (!t.agent) { clearTimeout(t.off); t.off = setTimeout(() => leave(t), NGHI) }
    return d
  }
  const raw = async (t, method, params) => {
    const d = await attach(t)
    if (params.frameId === t.id) params = { ...params, frameId: (await d.sendCommand('Page.getFrameTree')).frameTree.frame.id }
    return d.sendCommand(method, params)
  }

  const bits = (m) => [['alt', 1], ['control', 2], ['meta', 4], ['shift', 8]].filter(([, b]) => m & b).map(([n]) => n)
  const go = (t, url) => new Promise((ok) => {
    const wc = t.wc, done = (r) => { clearTimeout(late); wc.off('did-navigate', yes); wc.off('did-fail-load', no); wc.off('did-navigate-in-page', yes); ok(r) }
    const yes = () => done({ frameId: t.id })
    const no = (_, code, name, _u, main) => { if (main) done(code === -3 ? { frameId: t.id, errorText: 'net::ERR_ABORTED' } : { frameId: t.id, errorText: `net::${name}` }) }
    const late = setTimeout(yes, 25e3)
    wc.on('did-navigate', yes); wc.on('did-fail-load', no); wc.on('did-navigate-in-page', yes)
    wc.loadURL(url).catch(() => {})
  })

  // Lệnh làm bằng cách thường, không cần gắn bộ điều khiển.
  const PLAIN = {
    'Page.enable': () => {}, 'Runtime.enable': () => {}, 'Log.enable': () => {}, 'Page.addScriptToEvaluateOnNewDocument': () => {},
    'Runtime.runIfWaitingForDebugger': () => {}, 'Page.bringToFront': () => {}, 'Emulation.setFocusEmulationEnabled': () => {},
    'Page.navigate': (t, p) => go(t, p.url),
    'Page.reload': (t, p) => { t.error = null; p.ignoreCache ? t.wc.reloadIgnoringCache() : t.wc.reload() },
    'Page.stopLoading': (t) => t.wc.stop(),
    'Page.getNavigationHistory': (t) => { const h = t.wc.navigationHistory; return { currentIndex: h.getActiveIndex(), entries: h.getAllEntries().map((e, id) => ({ id, url: e.url, title: e.title })) } },
    'Page.navigateToHistoryEntry': (t, p) => t.wc.navigationHistory.goToIndex(p.entryId),
    'Page.handleJavaScriptDialog': (t, p) => { const one = [...hoi.asks.values()].find((a) => a.tab === t); if (!one) throw new Error('No dialog is open'); hoi.answer(one.id, p.accept, p.promptText) },
    'Page.startScreencast': (t, p) => cast.show(t, p),
    'Page.stopScreencast': (t) => { if (cast.tab === t) cast.show(null) },
    'Page.screencastFrameAck': () => { cast.busy = Math.max(0, cast.busy - 1); cast.push() },
    'Emulation.setDeviceMetricsOverride': (t, p) => {
      t.size = { width: p.width, height: p.height }
      trang.fit(t)
      t.wc.enableDeviceEmulation({ screenPosition: p.mobile ? 'mobile' : 'desktop', screenSize: t.size, viewSize: t.size, viewPosition: { x: 0, y: 0 }, deviceScaleFactor: 0, scale: 1 })
    },
    'Emulation.clearDeviceMetricsOverride': (t) => { t.size = null; t.wc.disableDeviceEmulation(); trang.fit(t) },
    'Input.dispatchMouseEvent': (t, p) => {
      t.used = Date.now()
      if (!Number.isFinite(p.x) || !Number.isFinite(p.y)) throw new Error('Missing coordinates')
      // Người dùng bấm theo phần của trang đang thấy; agent bấm theo toạ độ của trang, chưa tính phóng to.
      const zoom = p.part ? 1 : t.wc.getZoomFactor(), size = p.part ? t.shown || t.size || t.look || { width: 1280, height: 800 } : { width: 1, height: 1 }
      const at = { x: Math.round(p.x * size.width * zoom), y: Math.round(p.y * size.height * zoom), modifiers: bits(p.modifiers || 0) }
      const usual = () => {
      if (p.type === 'mouseWheel') return t.wc.sendInputEvent({ type: 'mouseWheel', ...at, deltaX: -p.deltaX, deltaY: -p.deltaY, canScroll: true, hasPreciseScrollingDeltas: true })
      const held = p.buttons & 1 ? ['leftButtonDown'] : p.buttons & 2 ? ['rightButtonDown'] : p.buttons & 4 ? ['middleButtonDown'] : []
      if (p.type === 'mouseMoved') return t.wc.sendInputEvent({ type: 'mouseMove', ...at, modifiers: [...at.modifiers, ...held] })
      if (p.type === 'mousePressed') t.wc.focus()
      t.wc.sendInputEvent({ type: p.type === 'mousePressed' ? 'mouseDown' : 'mouseUp', ...at, button: p.button, clickCount: p.clickCount || 1 })
      }
      if (!mang.alien(t)) return usual()
      if (p.type === 'mousePressed') t.wc.focus()
      return mang.mouse(t, p, at, p.modifiers || 0).then((done) => { if (!done) usual() }, usual)
    },
    'Input.dispatchKeyEvent': (t, p) => {
      t.used = Date.now()
      if (!t.wc.isFocused()) t.wc.focus()
      const inside = mang.keys(t)
      if (inside) return quiet(t).then((d) => d.sendCommand('Input.dispatchKeyEvent', p, inside)).then(() => {})
      const edit = { selectAll: 'selectAll', copy: 'copy', cut: 'cut', paste: 'paste', undo: 'undo', redo: 'redo' }[p.commands?.[0]]
      const names = { Enter: 'Return', ' ': 'Space', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down' }
      const keyCode = names[p.key] || p.key, modifiers = bits(p.modifiers || 0)
      if (p.type === 'keyUp') return t.wc.sendInputEvent({ type: 'keyUp', keyCode, modifiers })
      t.wc.sendInputEvent({ type: 'keyDown', keyCode, modifiers })
      // Trên Mac, phím soạn thảo do thanh menu xử lý, mà ở đây không có menu.
      if (edit && process.platform === 'darwin') return t.wc[edit]()
      if (p.text) t.wc.sendInputEvent({ type: 'char', keyCode: p.text === '\r' ? 'Return' : p.text, modifiers })
    },
    'Input.insertText': (t, p) => {
      t.used = Date.now()
      // Đang ghép dở thì chốt phần ghép, trên cùng đường đã gửi phần ghép.
      if (t.ime && t.wc.debugger.isAttached()) { t.ime = false; return t.wc.debugger.sendCommand('Input.insertText', { text: p.text }) }
      // Bộ gõ ngoài (EVKey, OpenKey, Unikey) xoá rồi gõ lại chữ có dấu: chữ phải đi cùng đường với phím xoá mới đúng thứ tự.
      if (p.typed && p.text.length <= 32 && !/[\ud800-\udfff\n\r\t]/.test(p.text)) {
        const inside = mang.keys(t)
        if (inside) return quiet(t).then(async (d) => { for (const c of p.text) await d.sendCommand('Input.dispatchKeyEvent', { type: 'char', text: c }, inside) })
        for (const c of p.text) t.wc.sendInputEvent({ type: 'char', keyCode: c })
        return
      }
      return mang.alien(t) ? mang.put(t, p.text) : t.wc.insertText(p.text)
    },
  }
  // Việc của riêng app.
  const OWN = {
    'XAgents.hello': () => ({ place: hinh.place, token: hinh.token, version: process.versions.chrome, electron: process.versions.electron }),
    'XAgents.answer': (p) => { hoi.answer(p.id, p.yes, p.text) },
    'XAgents.file': (p) => hoi[{ cancel: 'cancel', open: 'open', reveal: 'reveal' }[p.do]]?.(p.id),
    'XAgents.suggest': (p) => nho.suggest(p.text),
    'XAgents.history': (p) => nho.recent(p.most),
    'XAgents.forget': async (p) => {
      if (p.history) nho.forget()
      if (p.site) { const o = new URL(p.site); await ses.clearData({ origins: [o.origin] }) } else if (p.cookies) await ses.clearData({})
    },
    'XAgents.stats': () => ({ sent: hinh.sent, bytes: hinh.bytes }),
  }
  const chi = require('./chi')({ home, changed: soon })
  const mang = require('./mang')({ ses, hoi, attach, quiet })
  const TAB = {
    ...mang, mark: chi.mark,
    view: (t, p) => trang.look(t, p.width, p.height, p.scale),
    find: (t, p) => { if (!p.text) { t.finding = ''; t.wc.stopFindInPage('keepSelection'); return hinh.tell(t.id, { found: null }) } const same = t.finding === p.text; t.finding = p.text; t.wc.findInPage(p.text, { forward: !p.back, findNext: !same }) },
    zoom: (t, p) => trang.zoom(t, p.by),
    // Chữ đang gõ dở của bộ gõ, để tiếng Việt hiện ngay trong ô thay vì chờ xong chữ.
    compose: async (t, p) => {
      const d = t.wc.debugger, mine = !d.isAttached()
      t.ime = !!p.text
      if (mine) d.attach('1.3')
      const end = [...p.text].reduce((n, c) => n + c.length, 0)
      await d.sendCommand('Input.imeSetComposition', { text: p.text, selectionStart: end, selectionEnd: end }).catch(() => {})
      clearTimeout(t.off); t.off = setTimeout(() => { leave(t); t.agent = false }, t.agent ? NGHI : 3000)
    },
    inspect: (t, p) => { if (p.x >= 0) t.wc.inspectElement(p.x, p.y); else t.wc.isDevToolsOpened() ? t.wc.closeDevTools() : t.wc.openDevTools({ mode: 'detach' }) },
    mute: (t) => { t.muted = !t.wc.isAudioMuted(); t.wc.setAudioMuted(t.muted); soon() },
    ads: (t, p) => { chan.toggle(t.url, !!p.all); soon(); if (/^https?:/.test(t.url)) t.wc.reload() },
    hard: (t) => { t.error = null; t.wc.reloadIgnoringCache() },
    copyImage: (t, p) => t.wc.copyImageAt(p.x, p.y),
    save: (t, p) => t.wc.downloadURL(p.url),
    edit: (t, p) => { if (['cut', 'copy', 'paste', 'pasteAndMatchStyle', 'selectAll', 'undo', 'redo'].includes(p.do)) t.wc[p.do]() },
    pdf: async (t, p) => { fs.writeFileSync(p.path, await t.wc.printToPDF({ printBackground: true })) },
  }

  // Phím, chữ và chuột vào trang đúng thứ tự đã nhận, kể cả khi có cái phải chờ.
  const inOrder = (t, run) => {
    const r = t.waits ? t.line.then(run) : run()
    if (!r?.then) return r
    t.waits = (t.waits || 0) + 1
    // Trang treo thì đừng giữ phím mãi.
    t.line = Promise.race([r.catch(() => {}), new Promise((ok) => setTimeout(ok, 2000))]).finally(() => { t.waits-- })
    return r
  }
  const handle = async ({ id, method, params = {}, sessionId }) => {
    if (OWN[method]) return OWN[method](params)
    if (!sessionId) switch (method) {
      case 'Target.setDiscoverTargets': case 'Target.setAutoAttach': return {}
      case 'Target.createTarget': { const t = trang.open({ id: params.id, place: params.place || '', opener: params.opener, quiet: !!params.background, bot: !!params.background }); if (params.url && params.url !== 'about:blank') { trang.wake(t); await go(t, params.url) }; return { targetId: t.id } }
      case 'Target.closeTarget': { const t = trang.find(params.targetId); if (t) trang.close(t); return { success: true } }
      case 'Target.activateTarget': return {}
      case 'Browser.close': setImmediate(() => trang.quit()); return {}
      default: throw new Error(`${method} wasn't found`)
    }
    const t = trang.find(sessionId)
    if (!t) throw new Error('This tab is closed')
    // Trang trống chưa có gì để hỏi hay để bấm: chỉ dựng lên khi sắp có nội dung.
    if (t.asleep?.blank) {
      if (method === 'XAgents.view') return trang.look(t, params.width, params.height, params.scale)
      if (method === 'Page.getNavigationHistory') return { currentIndex: 0, entries: [] }
      if (method === 'Page.startScreencast' || method === 'Page.stopScreencast' || method === 'Page.screencastFrameAck') return PLAIN[method](t, params)
      if (method.startsWith('Input.') || method.startsWith('XAgents.') || ['Page.reload', 'Page.stopLoading'].includes(method) || (PLAIN[method] && !PLAIN[method].length)) return {}
    }
    const slept = t.asleep && !t.asleep.blank
    trang.wake(t)
    // Agent hỏi một trang vừa thức dậy thì chờ nó tải xong, kẻo đọc phải trang trắng.
    if (slept && !PLAIN[method] && !method.startsWith('XAgents.')) await new Promise((ok) => { t.wc.once('did-stop-loading', ok); setTimeout(ok, 15e3) })
    const own = method === 'XAgents.compose' ? TAB.compose : method.startsWith('Input.') && PLAIN[method]
    if (own) return inOrder(t, () => own(t, params))
    if (method.startsWith('XAgents.')) return TAB[method.slice(8)]?.(t, params)
    if (PLAIN[method]) return PLAIN[method](t, params)
    return raw(t, method, params)
  }

  let back = false, came
  const ready = new Promise((ok) => { came = ok })
  const run = async (text) => {
    let m
    try { m = JSON.parse(text) } catch { return }
    // Tab cũ chưa về đủ mà đã nhận lệnh thì sẽ mở nhầm một tab trống mang số của nó.
    if (!back) await ready
    try { write({ id: m.id, sessionId: m.sessionId, result: (await handle(m)) ?? {} }) } catch (e) { write({ id: m.id, sessionId: m.sessionId, error: { message: String(e?.message || e) } }) }
  }
  const listen = (input) => {
    let parts = []
    input.on('data', (d) => {
      for (let at; (at = d.indexOf(0)) >= 0; d = d.subarray(at + 1)) { parts.push(d.subarray(0, at)); const whole = Buffer.concat(parts).toString(); parts = []; run(whole) }
      if (d.length) parts.push(Buffer.from(d))
    })
    // Daemon tắt thì mình cũng tắt, nhớ ghi lại tab và cookie.
    input.on('close', () => trang.quit()); input.on('end', () => trang.quit()); input.on('error', () => trang.quit())
  }
  const start = async () => { try { await nho.restore() } finally { trang.restore(); back = true; came(); more() } }
  if (process.env.X_AGENTS_WEB_CONG) {
    const [port, token] = process.env.X_AGENTS_WEB_CONG.split(' ')
    const socket = net.connect(Number(port), '127.0.0.1', () => { socket.write(token); start() })
    socket.setNoDelay(true); out = socket; listen(socket)
  } else {
    out = new net.Socket({ fd: 4, readable: false, writable: true }); out.on('error', () => {})
    listen(new net.Socket({ fd: 3, readable: true, writable: false }))
    start()
  }
}

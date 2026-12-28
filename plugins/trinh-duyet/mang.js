// Nhật ký mạng của từng tab, và những thứ e2e hay cần: trả lời giả, chặn, khung con khác nguồn, chờ file tải xong.
'use strict'
const { clipboard } = require('electron')

const NHO = 300
module.exports = ({ ses, hoi, attach, quiet }) => {
  const began = new Map()
  const only = { urls: ['http://*/*', 'https://*/*', 'ws://*/*', 'wss://*/*'] }
  const put = (d, end) => {
    const tab = d.webContents?.tab, at = began.get(d.id)
    began.delete(d.id)
    if (!tab) return
    const net = tab.net ||= []
    net.push({ method: d.method, url: d.url, type: d.resourceType, ms: at ? Math.round(d.timestamp - at) : 0, ...end })
    if (net.length > NHO) net.shift()
  }
  ses.webRequest.onSendHeaders(only, (d) => { began.set(d.id, d.timestamp); if (began.size > 2000) began.delete(began.keys().next().value) })
  ses.webRequest.onCompleted(only, (d) => put(d, { status: d.statusCode, cache: d.fromCache }))
  ses.webRequest.onErrorOccurred(only, (d) => put(d, { status: 0, error: d.error.replace('net::', '') }))

  const fits = (pattern, url) => pattern.includes('*') ? new RegExp('^' + pattern.split('*').map((p) => p.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*') + '$').test(url) : url.includes(pattern)
  const paused = async (tab, p) => {
    const d = tab.wc.debugger, r = (tab.routes || []).find((r) => fits(r.pattern, p.request.url)), send = (m, a) => d.sendCommand(m, { requestId: p.requestId, ...a }).catch(() => {})
    if (!r) return send('Fetch.continueRequest', {})
    r.used++
    if (r.block) return send('Fetch.failRequest', { errorReason: 'BlockedByClient' })
    const headers = [{ name: 'content-type', value: r.type }, { name: 'access-control-allow-origin', value: '*' }, { name: 'access-control-allow-headers', value: '*' }, { name: 'access-control-allow-methods', value: '*' }]
    return send('Fetch.fulfillRequest', { responseCode: p.request.method === 'OPTIONS' ? 204 : r.status, responseHeaders: headers, body: p.request.method === 'OPTIONS' ? '' : Buffer.from(r.body).toString('base64') })
  }

  // Khung khác nguồn là một chương trình riêng, phải nối riêng. Số thứ tự của khung giữ nguyên trong suốt đời của nó.
  const free = (tab) => { const used = new Set([...tab.subs.values()].map((s) => s.n)); let n = 1; while (used.has(n)) n++; return n }
  const watch = async (tab) => {
    const d = tab.wc.debugger
    if (tab.watched === d && tab.subs) return
    tab.watched = d; tab.subs = new Map()
    d.on('message', (_, method, p, from) => {
      if (method === 'Fetch.requestPaused') return paused(tab, p)
      if (method === 'Target.attachedToTarget' && p.targetInfo.type === 'iframe') {
        tab.subs.set(p.sessionId, { n: free(tab), session: p.sessionId, id: p.targetInfo.targetId, url: p.targetInfo.url, parent: from || '' })
        d.sendCommand('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, p.sessionId).catch(() => {})
      } else if (method === 'Target.detachedFromTarget') tab.subs.delete(p.sessionId)
      else if (method === 'Target.targetInfoChanged') for (const s of tab.subs.values()) if (s.id === p.targetInfo.targetId) s.url = p.targetInfo.url
    })
    d.once('detach', () => { d.removeAllListeners('message'); tab.watched = tab.subs = null })
  }
  const boxes = async (tab) => {
    const d = tab.wc.debugger, at = new Map(), out = []
    const place = async (s) => {
      if (at.has(s.session)) return at.get(s.session)
      const up = s.parent && tab.subs.get(s.parent), from = up ? await place(up) : { x: 0, y: 0 }
      let box = null
      try {
        const { backendNodeId } = await d.sendCommand('DOM.getFrameOwner', { frameId: s.id }, s.parent || undefined)
        const q = (await d.sendCommand('DOM.getBoxModel', { backendNodeId }, s.parent || undefined)).model.content
        s.owner = backendNodeId
        if (from) box = { x: from.x + q[0], y: from.y + q[1], width: q[2] - q[0], height: q[5] - q[1] }
      } catch {}
      at.set(s.session, box)
      return box
    }
    for (const s of tab.subs.values()) { const b = await place(s); if (b && b.width > 20 && b.height > 10) out.push({ n: s.n, url: s.url, session: s.session, parent: s.parent, ...b }) }
    return out
  }
  const connect = async (tab) => tie(tab, await attach(tab))
  // Như trên nhưng cho người dùng: không báo là agent đang lái.
  const link = async (tab) => tie(tab, await quiet(tab))
  const tie = async (tab, d) => {
    const fresh = !tab.subs
    await watch(tab)
    if (fresh) {
      await d.sendCommand('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true })
      // Khung có sẵn được báo ngay sau đó; khung lồng trong khung cần thêm một nhịp.
      if (tab.subs.size) await new Promise((ok) => setTimeout(ok, 30))
    }
    return d
  }

  // Chuột gửi vào trang không tự sang được khung chạy ở chương trình khác (ô thanh toán, captcha, nút đăng nhập Google):
  // Chromium chỉ chuyển giùm khi có cửa sổ thật. Nên tự tìm khung nằm dưới chuột rồi gửi thẳng vào đó.
  const alien = (tab) => {
    if (Date.now() - (tab.alienAt || 0) > 400) {
      tab.alienAt = Date.now()
      try { const main = tab.wc.mainFrame; tab.alien = main.framesInSubtree.some((f) => f.processId !== main.processId) } catch { tab.alien = false }
    }
    return tab.alien
  }
  const owner = async (d, session, x, y) => {
    const find = `(() => { let e = document.elementFromPoint(${x}, ${y}); while (e?.shadowRoot?.elementFromPoint(${x}, ${y}) && e.shadowRoot.elementFromPoint(${x}, ${y}) !== e) e = e.shadowRoot.elementFromPoint(${x}, ${y}); return e })()`
    const { result } = await d.sendCommand('Runtime.evaluate', { expression: find }, session)
    if (!result.objectId) return 0
    const { node } = await d.sendCommand('DOM.describeNode', { objectId: result.objectId }, session)
    d.sendCommand('Runtime.releaseObject', { objectId: result.objectId }, session).catch(() => {})
    return node.backendNodeId
  }
  const under = async (tab, d, at, exact) => {
    if (exact || Date.now() - (tab.boxedAt || 0) > 200) { tab.boxes = await boxes(tab); tab.boxedAt = Date.now() }
    let here = null
    for (let deeper = true; deeper;) {
      deeper = false
      for (const b of tab.boxes) {
        if (b.parent !== (here?.session || '') || at.x < b.x || at.y < b.y || at.x >= b.x + b.width || at.y >= b.y + b.height) continue
        // Có thứ khác nằm đè lên khung thì cú bấm là của thứ đó.
        if (exact && await owner(d, b.parent || undefined, at.x - (here?.x || 0), at.y - (here?.y || 0)) !== tab.subs.get(b.session)?.owner) continue
        here = b; deeper = true; break
      }
    }
    return here
  }
  // Trả về false khi chỗ đó là của chính trang, để gửi theo đường thường.
  const mouse = async (tab, p, at, bits) => {
    const d = await link(tab), down = p.type === 'mousePressed', held = tab.grip !== undefined
    const to = held && !down ? tab.grip && tab.subs?.has(tab.grip.session) ? tab.grip : null : await under(tab, d, at, down || p.type === 'mouseReleased')
    if (down) tab.grip = tab.typing = to
    if (p.type === 'mouseReleased') tab.grip = undefined
    if (!to) return false
    // Rê chuột thì chỉ cái mới nhất đáng gửi: chờ từng cái là con trỏ chạy sau tay.
    if (p.type === 'mouseMoved' && !p.button?.replace('none', '')) {
      if (tab.moving) return true
      tab.moving = true
      d.sendCommand('Input.dispatchMouseEvent', { type: p.type, x: at.x - to.x, y: at.y - to.y, button: 'none', buttons: p.buttons || 0, modifiers: bits }, to.session).catch(() => {}).finally(() => { tab.moving = false })
      return true
    }
    await d.sendCommand('Input.dispatchMouseEvent', { type: p.type, x: at.x - to.x, y: at.y - to.y, button: p.button || 'none', buttons: p.buttons || 0, clickCount: p.clickCount || 0, modifiers: bits, ...(p.type === 'mouseWheel' ? { deltaX: p.deltaX, deltaY: p.deltaY } : {}) }, to.session)
    return true
  }

  return {
    alien, mouse,
    // Phím cũng vậy: trả về khung đang được gõ, nếu nó là của trang khác.
    keys: (tab) => {
      const to = alien(tab) && tab.typing
      try { return to && tab.subs?.has(to.session) && tab.wc.focusedFrame && tab.wc.focusedFrame.processId !== tab.wc.mainFrame.processId ? to.session : null } catch { return null }
    },
    // `insertText` của Electron hỏng khi ô nằm ở khung của trang khác.
    put: async (tab, text) => { await (await link(tab)).sendCommand('Input.insertText', { text }) },
    network: (t, p) => {
      if (p.clear) { t.net = []; return { text: 'cleared' } }
      let all = t.net || []
      if (p.failed) all = all.filter((r) => !r.status || r.status >= 400)
      if (p.url) all = all.filter((r) => fits(p.url, r.url))
      const line = (r) => `${r.status || r.error} ${r.method} ${r.url.length > 200 ? r.url.slice(0, 200) + '…' : r.url}  ${r.type}${r.cache ? ' cached' : ` ${r.ms}ms`}`
      const cut = all.slice(-(p.limit || 50))
      return { text: cut.length ? (all.length > cut.length ? `(${all.length - cut.length} earlier)\n` : '') + cut.map(line).join('\n') : '(no requests)' }
    },
    hold: async (t) => { t.hold = true; await connect(t) },
    release: (t) => { t.hold = false; t.routes = []; t.cred = null; t.granted = null; t.agent = false; clearTimeout(t.off); if (t.wc.debugger.isAttached()) t.wc.debugger.detach() },
    route: async (t, p) => {
      const d = await connect(t)
      t.routes ||= []
      if (p.do === 'list') return { text: t.routes.map((r) => `${r.pattern} → ${r.block ? 'blocked' : `${r.status} ${r.type}`} (used ${r.used})`).join('\n') || '(no routes)' }
      if (p.do === 'off') t.routes = p.pattern ? t.routes.filter((r) => r.pattern !== p.pattern) : []
      else t.routes.unshift({ pattern: p.pattern, block: p.do === 'block', status: p.status || 200, body: p.body || '', type: p.type || (/^\s*[[{]/.test(p.body || '') ? 'application/json' : 'text/plain; charset=utf-8'), used: 0 })
      await (t.routes.length ? d.sendCommand('Fetch.enable', { patterns: [{ urlPattern: '*' }] }) : d.sendCommand('Fetch.disable'))
      return { text: 'done' }
    },
    auth: (t, p) => { t.cred = p.user ? [p.user, p.pass || ''] : null },
    allow: (t, p) => { (t.granted ||= new Set()).add(p.kind) },
    clipboard: async (t, p) => { if (typeof p.text === 'string') { await clipboard.writeText(p.text); return { text: 'copied' } } return { text: String(await clipboard.readText()) } },
    expect: (t, p) => { hoi.saveTo = p.path || null; t.expects = p.path || null },
    arrived: (t) => { const f = [...hoi.files.values()].reverse().find((f) => f.path === t.expects); return f ? { state: f.state, path: f.path } : {} },
    frames: async (t) => { await connect(t); return { frames: (await boxes(t)).map(({ session, parent, ...f }) => f) } },
    insert: async (t, p) => (await connect(t)).sendCommand('Input.insertText', { text: p.text }),
    // Kéo thả của HTML5: để hệ điều hành kéo thật thì không ai thả được, nên giữ lại rồi tự đưa tới đích.
    drag: async (t, p) => {
      const d = await connect(t), mouse = (type, at, buttons) => d.sendCommand('Input.dispatchMouseEvent', { type, x: at[0], y: at[1], button: buttons || type === 'mouseReleased' ? 'left' : 'none', buttons, clickCount: type === 'mouseMoved' ? 0 : 1 })
      let data = null
      const hear = (_, m, q) => { if (m === 'Input.dragIntercepted') data = q.data }
      d.on('message', hear)
      await d.sendCommand('Input.setInterceptDrags', { enabled: true })
      try {
        await mouse('mouseMoved', p.from, 0); await mouse('mousePressed', p.from, 1)
        let entered = false
        for (let i = 1; i <= 10; i++) {
          const at = [0, 1].map((k) => p.from[k] + (p.to[k] - p.from[k]) * i / 10)
          if (!data) { await mouse('mouseMoved', at, 1); await new Promise((ok) => setTimeout(ok, 16)) }
          else { await d.sendCommand('Input.dispatchDragEvent', { type: entered ? 'dragOver' : 'dragEnter', x: at[0], y: at[1], data }); entered = true }
        }
        if (data) for (const type of ['dragOver', 'drop']) await d.sendCommand('Input.dispatchDragEvent', { type, x: p.to[0], y: p.to[1], data })
        await mouse('mouseReleased', p.to, 0)
      } finally { d.off('message', hear); await d.sendCommand('Input.setInterceptDrags', { enabled: false }).catch(() => {}) }
    },
    in: async (t, p) => {
      const d = await connect(t), s = [...t.subs.values()].find((s) => s.n === p.frame)
      if (!s) throw new Error(`Frame f${p.frame} is gone. Take a new snapshot`)
      return d.sendCommand(p.method, p.params.frameId === t.id ? { ...p.params, frameId: s.id } : p.params, s.session)
    },
  }
}

// Chặn quảng cáo và theo dõi. Phần lớn bộ nhớ của một trang báo là của các khung quảng cáo: mỗi tên miền lạ là thêm
// một chương trình. Luật lấy từ EasyList, EasyPrivacy và ABPVN, tải về mỗi tuần. Chỉ dùng luật theo tên miền, nên tra
// một địa chỉ là vài lần tra bảng, không phải thử hàng chục nghìn mẫu.
'use strict'
const fs = require('node:fs')
const path = require('node:path')

const EASY = 'https://raw.githubusercontent.com/easylist/easylist/master/'
const LISTS = (process.env.X_AGENTS_WEB_LUAT || [
  `${EASY}easylist/easylist_adservers.txt`, `${EASY}easylist/easylist_thirdparty.txt`, `${EASY}easylist/easylist_allowlist.txt`,
  `${EASY}easyprivacy/easyprivacy_trackingservers.txt`, `${EASY}easyprivacy/easyprivacy_trackingservers_general.txt`, `${EASY}easyprivacy/easyprivacy_thirdparty.txt`, `${EASY}easyprivacy/easyprivacy_allowlist.txt`,
  'https://raw.githubusercontent.com/abpvn/abpvn/master/filter/abpvn.txt',
].join(' ')).split(' ')
const TUAN = 7 * 24 * 3600e3
const KINDS = { script: 'script', image: 'image', stylesheet: 'stylesheet', subFrame: 'subdocument', xhr: 'xmlhttprequest', font: 'font', media: 'media', object: 'object', ping: 'ping', webSocket: 'websocket', other: 'other', cspReport: 'other' }
const NAMES = new Set(Object.values(KINDS))

// Tên miền gốc của một trang. Đủ dùng để biết hai địa chỉ có cùng nhà không: `a.vnexpress.net`, `b.gov.vn`.
const root = (host) => {
  const p = host.split('.')
  return p.slice(p.length > 2 && p.at(-1).length === 2 && /^(com|net|org|edu|gov|co|ac|info|name|biz|or|ne|go)$/.test(p.at(-2)) ? -3 : -2).join('.')
}
const isLocal = (host) => /^(localhost|.*\.localhost|.*\.local|.*\.test|127\..*|10\..*|192\.168\..*|172\.(1[6-9]|2\d|3[01])\..*|0\.0\.0\.0|\[.*\]|)$/.test(host) || !host.includes('.')
const under = (host, names) => names.some((n) => host === n || host.endsWith('.' + n))

const LINE = /^(@@)?\|\|([a-z0-9][a-z0-9.-]*)(?=([\^/|*:$]|$))([^$]*)(?:\$(.*))?$/i
const parse = (text, rules) => {
  let n = 0
  for (const line of text.split('\n')) {
    const m = LINE.exec(line.trim())
    if (!m) continue
    const [, allow, host, , rest, opts] = m
    // Tên miền viết dở (`||ads.`) thì không tra theo bảng được.
    if (!host.includes('.') || host.endsWith('.') || (!rest && !opts)) continue
    const table = allow ? rules.allow : rules.block, name = host.toLowerCase(), plain = (rest === '^' || rest === '') && !opts
    const old = table.get(name)
    if (plain) table.set(name, true)
    else if (old !== true) { const one = `${rest}$${opts || ''}`; old ? old.push(one) : table.set(name, [one]) }
    n++
  }
  return n
}
// Luật có thêm điều kiện: chỉ đọc kỹ khi thật sự gặp tên miền đó.
const read = (raw) => {
  if (typeof raw !== 'string') return raw
  const at = raw.indexOf('$'), rest = raw.slice(0, at), r = { third: null, on: null, off: [], only: [], not: [], never: false, path: null }
  for (const o of raw.slice(at + 1).split(',').filter(Boolean)) {
    const no = o.startsWith('~'), name = no ? o.slice(1) : o
    if (name === 'third-party' || name === '3p') r.third = !no
    else if (NAMES.has(name)) no ? r.off.push(name) : (r.on ??= []).push(name)
    else if (name.startsWith('domain=')) for (const d of name.slice(7).split('|')) d.startsWith('~') ? r.not.push(d.slice(1)) : r.only.push(d)
    else if (!['match-case', 'important', 'all'].includes(name)) r.never = true
  }
  if (rest && rest !== '^') r.path = new RegExp('^' + rest.replace(/[.+?{}()[\]\\/]/g, '\\$&').replace(/\*+/g, '.*').replace(/\^/g, '(?:[^\\w.%-]|$)').replace(/\|$/, '$').replace(/\|/g, '\\|'), 'i')
  return r
}
const hit = (table, host, tail, kind, page, third) => {
  for (let h = host; h.includes('.'); h = h.slice(h.indexOf('.') + 1)) {
    const found = table.get(h)
    if (!found) continue
    if (found === true) return true
    for (let i = 0; i < found.length; i++) {
      const r = found[i] = read(found[i])
      if (r.never || (r.third !== null && r.third !== third) || (r.on && !r.on.includes(kind)) || r.off.includes(kind)) continue
      if ((r.only.length && !under(page, r.only)) || under(page, r.not) || (r.path && !r.path.test(tail))) continue
      return true
    }
  }
  return false
}

const engine = () => {
  const rules = { block: new Map(), allow: new Map() }
  return {
    rules, add: (text) => parse(text, rules),
    // Trang có được phép tải địa chỉ này không.
    blocks(url, kind, page) {
      const m = /^(?:https?|wss?):\/\/(?:[^/?#@]*@)?(\[[^\]]*\]|[^/:?#]*)(.*)$/i.exec(url)
      if (!m) return false
      const host = m[1].toLowerCase(), third = root(host) !== root(page)
      // Của chính trang thì để yên: chặn nhầm là hỏng trang.
      if (!third || isLocal(host)) return false
      return hit(rules.block, host, m[2], kind, page, third) && !hit(rules.allow, host, m[2], kind, page, third)
    },
  }
}

const start = ({ ses, nho, home }) => {
  const dir = path.join(home, 'luat'), set = nho.read('chan.json', { off: false, sites: [] })
  let now = engine()
  const file = (i) => path.join(dir, `${i}.txt`)
  const load = () => {
    const next = engine()
    for (let i = 0; i < LISTS.length; i++) try { next.add(fs.readFileSync(file(i), 'utf8')) } catch {}
    now = next
  }
  const fetchAll = async () => {
    fs.mkdirSync(dir, { recursive: true })
    let got = 0
    for (let i = 0; i < LISTS.length; i++) {
      try {
        if (Date.now() - fs.statSync(file(i)).mtimeMs < TUAN) continue
      } catch {}
      try {
        const r = await fetch(LISTS[i], { signal: AbortSignal.timeout(60e3) }), text = r.ok ? await r.text() : ''
        // Trang báo lỗi hay file cụt thì giữ bản cũ.
        if (!/^(@@)?\|\|/m.test(text)) continue
        fs.writeFileSync(file(i) + '.tmp', text); fs.renameSync(file(i) + '.tmp', file(i)); got++
      } catch {}
    }
    if (got) load()
  }
  // `fetch` của Node không đi qua proxy của hệ thống, nên mượn đường mạng của Chromium.
  const fetch = (url, o) => ses.fetch(url, { ...o, credentials: 'omit' })
  if (!set.off) load()
  setTimeout(() => { if (!set.off) fetchAll() }, 5e3).unref()
  setInterval(() => { if (!set.off) fetchAll() }, 6 * 3600e3).unref()

  const host = (url) => { try { return new URL(url).hostname } catch { return '' } }
  const free = (page) => set.off || isLocal(page) || set.sites.includes(root(page))
  const self = {
    onhit: () => {},
    // `on` đang chặn, `site` trang này được miễn, `off` tắt hẳn, trống là không áp dụng (trang trên máy, trang trống).
    state: (url) => { const page = host(url); return set.off ? 'off' : isLocal(page) ? '' : set.sites.includes(root(page)) ? 'site' : 'on' },
    toggle(url, all) {
      const page = root(host(url))
      if (all) { set.off = !set.off; if (set.off) now = engine(); else { load(); fetchAll() } } else if (page) set.sites = set.sites.includes(page) ? set.sites.filter((s) => s !== page) : [...set.sites, page]
      nho.write('chan.json', set)
    },
  }
  ses.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*', 'ws://*/*', 'wss://*/*'] }, (d, done) => {
    if (d.resourceType === 'mainFrame') return done({})
    // Trong lúc chuyển trang, `getURL` của tab còn là trang cũ; khung trên cùng thì luôn đúng.
    let top = ''
    try { top = d.frame?.top?.url || d.webContents?.getURL() || d.referrer } catch { top = d.referrer }
    const page = host(top || '')
    if (!page || free(page) || !now.blocks(d.url, KINDS[d.resourceType] || 'other', page)) return done({})
    self.onhit(d.webContents)
    done({ cancel: true })
    // Khung bị chặn thì Chromium vẽ trang báo lỗi vào đó, tốn thêm một chương trình. Bảo trang mẹ cất khung đi.
    if (d.resourceType === 'subFrame') try { (d.frame?.parent || d.webContents?.mainFrame)?.send('cat-khung', d.url) } catch {}
  })
  return self
}
module.exports = Object.assign(start, { engine, root, isLocal })

// Những gì phải còn sau khi tắt: tab đang mở, cookie của phiên đăng nhập, quyền đã cho, lịch sử.
'use strict'
const fs = require('node:fs')
const path = require('node:path')

module.exports = (home, ses) => {
  const read = (name, other) => { try { return JSON.parse(fs.readFileSync(path.join(home, name), 'utf8')) } catch { return other } }
  // Ghi ra file khác rồi đổi tên: mất điện giữa chừng thì còn bản cũ.
  const write = (name, value) => {
    const to = path.join(home, name)
    try { fs.writeFileSync(to + '.tmp', JSON.stringify(value), { mode: 0o600 }); fs.renameSync(to + '.tmp', to) } catch (e) { console.error(name, e) }
  }
  const later = {}
  const soon = (name, value) => { clearTimeout(later[name]); later[name] = setTimeout(() => write(name, value()), 1500) }

  // Nhiều trang giữ đăng nhập bằng cookie không ghi hạn. Chromium bỏ chúng khi tắt, nên mỗi lần cập nhật là phải
  // đăng nhập lại; Chrome thật thì giữ khi mở lại tab cũ. Ở đây làm như Chrome.
  const COOKIES = 'phien.json'
  const url = (c) => `http${c.secure ? 's' : ''}://${c.domain.replace(/^\./, '')}${c.path}`
  const saveCookies = async () => {
    const all = await ses.cookies.get({ session: true })
    write(COOKIES, all.map((c) => ({ url: url(c), name: c.name, value: c.value, path: c.path, secure: c.secure, httpOnly: c.httpOnly, sameSite: c.sameSite, ...(c.hostOnly ? {} : { domain: c.domain }) })))
  }
  let timer = null
  ses.cookies.on('changed', (_, cookie) => { if (cookie.session && !timer) timer = setTimeout(() => { timer = null; saveCookies().catch(console.error) }, 3000) })

  const history = read('lich-su.json', [])
  return {
    read, write, soon,
    async restore() { for (const c of read(COOKIES, [])) await ses.cookies.set(c).catch(() => {}) },
    async close() { for (const name in later) clearTimeout(later[name]); await saveCookies().catch(console.error); await ses.cookies.flushStore().catch(() => {}); write('lich-su.json', history) },
    history,
    visited(url, title, icon) {
      if (!/^https?:/.test(url)) return
      const at = history.findIndex((h) => h.url === url)
      const old = at < 0 ? { url, times: 0 } : history.splice(at, 1)[0]
      history.push({ url, title: title || old.title || '', icon: icon || old.icon || '', times: old.times + (title ? 0 : 1), last: Date.now() })
      if (history.length > 5000) history.splice(0, history.length - 5000)
      soon('lich-su.json', () => history)
    },
    // Gợi ý khi gõ địa chỉ: đúng đầu tên miền trước, rồi tới trang hay vào.
    suggest(text) {
      const plain = (s) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/đ/gi, 'd').toLowerCase()
      const want = plain(text).split(/\s+/).filter(Boolean)
      // Chưa gõ gì: những trang hay vào, mỗi nơi một.
      if (!want.length) {
        const from = new Set(), often = [...history].sort((a, b) => b.times - a.times || b.last - a.last)
        return often.filter((h) => { const o = h.url.split('/')[2]; return !/^(localhost|127\.|\[)/.test(o) && !from.has(o) && from.add(o) }).slice(0, 8).map(({ url, title, icon }) => ({ url, title, icon }))
      }
      const score = (h) => {
        const bare = plain(h.url).replace(/^https?:\/\/(www\.)?/, ''), all = bare + ' ' + plain(h.title)
        if (!want.every((w) => all.includes(w))) return 0
        return (bare.startsWith(want[0]) ? 100 : 0) + Math.min(h.times, 50) + (h.url.split('/').length < 5 ? 10 : 0)
      }
      return history.map((h) => [score(h), h]).filter(([s]) => s).sort((a, b) => b[0] - a[0] || b[1].last - a[1].last).slice(0, 8).map(([, h]) => ({ url: h.url, title: h.title, icon: h.icon }))
    },
    // Những trang vừa vào, mới nhất trước.
    recent(most) { return history.slice(-Math.min(most || 50, 500)).reverse().map(({ url, title, icon, last }) => ({ url, title, icon, last })) },
    forget() { history.length = 0; write('lich-su.json', history) },
  }
}

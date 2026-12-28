// Đường hình: mỗi khung trong app nối thẳng vào đây, không vòng qua daemon. Nối xong thì gửi mã rồi số của tab muốn xem
// (một byte độ dài đi trước). Mỗi gói trả về: 40 byte đầu rồi tới dữ liệu.
//   'XAGH', loại, số thứ tự, rộng, cao (cả trang), x, y, rộng, cao (phần đổi), số byte
// Loại 1: điểm ảnh BGRA của phần đổi. Loại 2: JSON (con trỏ, liên kết đang rê). App trả về số thứ tự đã nhận.
// App chưa nhận xong hình trước thì hình mới gộp lại chờ: máy chậm thì ít hình hơn chứ không bao giờ trễ dồn.
'use strict'
const net = require('node:net')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')

const HEAD = 40
// So theo dải ngang rồi theo khúc của từng dòng, tính bằng điểm ảnh.
const BAND = 32, SIDE = 128
module.exports = async (home) => {
  const token = crypto.randomBytes(16).toString('hex')
  const viewers = new Map()
  const head = (kind, seq, w, h, r, bytes) => {
    const b = Buffer.allocUnsafe(HEAD)
    b.write('XAGH', 0, 'latin1')
    ;[kind, seq, w, h, r.x, r.y, r.width, r.height, bytes].forEach((n, i) => b.writeUInt32LE(n >>> 0, 4 + i * 4))
    return b
  }
  // So hình mới với hình đã gửi để biết chỗ nào đổi. Chromium cũng báo vùng đổi, nhưng hình nào nó bỏ qua thì vùng đổi của
  // hình đó mất luôn, để lại những mảng trống. So cả trang chỉ tốn chừng một phần nghìn giây.
  const send = (v) => {
    if (v.busy || !v.next) return
    const image = v.next
    v.next = null
    const { width, height } = image.getSize(1)
    const bits = image.getBitmap(), row = width * 4, size = row * height
    if (!size || bits.length < size) return
    const parts = []
    if (!v.old || v.width !== width || v.height !== height) {
      Object.assign(v, { width, height })
      parts.push({ x: 0, y: 0, width, height })
    } else {
      let run = null
      for (let y = 0; y < height; y += BAND) {
        const from = y * row, to = Math.min(height, y + BAND) * row
        if (!bits.compare(v.old, from, to, from, to)) { run = null; continue }
        let left = width, right = 0
        for (let at = from; at < to; at += row) {
          for (let x = 0; x < left; x += SIDE) { const e = at + Math.min(width, x + SIDE) * 4; if (bits.compare(v.old, at + x * 4, e, at + x * 4, e)) { left = x; break } }
          for (let x = Math.floor((width - 1) / SIDE) * SIDE; x + SIDE > right && x >= 0; x -= SIDE) { const e = Math.min(width, x + SIDE); if (bits.compare(v.old, at + x * 4, at + e * 4, at + x * 4, at + e * 4)) { right = Math.max(right, e); break } }
        }
        if (!run) parts.push(run = { x: left, y, width: right - left, height: 0 })
        const end = Math.max(run.x + run.width, right)
        run.x = Math.min(run.x, left); run.width = end - run.x; run.height = to / row - run.y
      }
    }
    // Giữ luôn hình này làm mốc, không chép: vùng nhớ của nó còn chừng nào hình còn được giữ.
    v.old = bits; v.held = image
    if (!parts.length) return
    v.busy = true
    v.socket.cork()
    for (const r of parts) {
      let body
      if (r.width === width) body = bits.subarray(r.y * row, (r.y + r.height) * row)
      else {
        body = Buffer.allocUnsafe(r.width * r.height * 4)
        for (let i = 0; i < r.height; i++) { const from = (r.y + i) * row + r.x * 4; bits.copy(body, i * r.width * 4, from, from + r.width * 4) }
      }
      v.socket.write(head(1, ++v.seq, width, height, r, body.length)); v.socket.write(body)
      self.sent++; self.bytes += body.length
    }
    v.socket.uncork()
  }
  const server = net.createServer((socket) => {
    socket.setNoDelay(true)
    let said = Buffer.alloc(0), v = null, id
    socket.on('data', (d) => {
      said = Buffer.concat([said, d])
      if (!v) {
        const n = token.length
        if (said.length <= n || said.length < n + 1 + said[n]) return
        if (said.subarray(0, n).toString('latin1') !== token) return socket.destroy()
        id = said.subarray(n + 1, n + 1 + said[n]).toString(); said = said.subarray(n + 1 + said[n])
        const old = viewers.get(id)
        viewers.set(id, v = { socket, seq: 0, busy: false, next: null, old: null, width: 0, height: 0 })
        old?.socket.destroy()
        self.onviewer(id, true)
      }
      while (said.length >= 4) { if (said.readUInt32LE(0) === v.seq) v.busy = false; said = said.subarray(4) }
      send(v)
    })
    const gone = () => { if (v && viewers.get(id) === v) { viewers.delete(id); self.onviewer(id, false) } }
    socket.on('close', gone); socket.on('error', gone)
  })
  const file = path.join(home, 'hinh.sock')
  let place
  if (process.platform === 'win32') {
    await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
    place = `127.0.0.1:${server.address().port}`
  } else {
    try { fs.unlinkSync(file) } catch {}
    await new Promise((ok) => server.listen(file, ok))
    fs.chmodSync(file, 0o600)
    place = file
  }
  const self = {
    place, token, sent: 0, bytes: 0, onviewer() {},
    watched: (id) => viewers.has(id),
    paint(id, image) {
      const v = viewers.get(id)
      if (!v) return
      v.next = image
      send(v)
    },
    tell(id, what) {
      const v = viewers.get(id)
      if (!v) return
      const body = Buffer.from(JSON.stringify(what))
      v.socket.write(Buffer.concat([head(2, v.seq, 0, 0, { x: 0, y: 0, width: 0, height: 0 }, body.length), body]))
    },
  }
  return self
}

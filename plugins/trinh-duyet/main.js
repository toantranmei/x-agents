// Trình duyệt của x-agents. Phần chạy nền (daemon) mở chương trình này và nói chuyện qua hai ống, theo đúng giao thức
// mà nó dùng với Chrome (CDP), nên agent và người dùng chung một bộ tab. Hình thì đi thẳng tới app, xem hinh.js.
'use strict'
const { app, session, Menu } = require('electron')
const path = require('node:path')

const home = process.env.X_AGENTS_WEB
if (!home) { console.error('This program is started by x-agents.'); process.exit(2) }
app.setPath('userData', path.join(home, 'du-lieu'))
app.setPath('sessionData', path.join(home, 'du-lieu'))
// Khai đúng là Electron, chỉ bỏ tên app: Google từ chối trình duyệt tự nhận là Chrome.
app.userAgentFallback = app.userAgentFallback.replace(/ x-agents[^ ]*\/\S+/i, '')
// Không có biểu tượng ở Dock và không giành cửa sổ đang dùng.
if (process.platform === 'darwin') app.setActivationPolicy('prohibited')
app.commandLine.appendSwitch('disable-features', 'FedCm,FedCmWithoutWellKnownEnforcement')
if (!app.requestSingleInstanceLock()) process.exit(3)

app.on('window-all-closed', () => {})
process.on('uncaughtException', (e) => console.error('error:', e))
process.on('unhandledRejection', (e) => console.error('error:', e))

app.whenReady().then(async () => {
  const ses = session.fromPartition('persist:x-agents')
  const nho = require('./nho')(home, ses)
  const hinh = await require('./hinh')(home)
  const hoi = require('./hoi')(ses, nho)
  const chan = require('./chan')({ ses, nho, home })
  // Cửa sổ đăng nhập là cửa sổ thật: trên Mac, phím chép dán của nó đi qua thanh menu.
  Menu.setApplicationMenu(process.platform === 'darwin' ? Menu.buildFromTemplate([{ role: 'appMenu' }, { role: 'editMenu' }, { role: 'windowMenu' }]) : null)
  const trang = require('./trang')({ ses, nho, home, hinh, hoi, chan })
  require('./cong')({ ses, trang, hinh, hoi, nho, chan, home })
})

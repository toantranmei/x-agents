//! Plugin: danh sách, cài, gỡ và tự cập nhật ở luồng nền. Trang hiển thị nằm ở `ui/organisms/plugins.rs`.

use crate::fresh;
use gpui::*;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};
use x_agents_core::paths::Paths;
use x_agents_lang::t;
pub use x_agents_update::plugin::{BROWSER, Installed, OFFICE, Offer};
use x_agents_update::plugin::{install, installed, offers, remove};

const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Debug, PartialEq)]
pub enum Doing {
    /// Đã tải bao nhiêu trên tổng số byte.
    Loading(u64, u64),
    Failed(String),
}

pub struct Plugins {
    paths: Paths,
    pub offers: Vec<Offer>,
    pub now: HashMap<String, Installed>,
    pub doing: HashMap<String, Doing>,
    /// Vừa lên bản mới, trình duyệt đang mở thì phải mở lại mới dùng.
    pub renewed: Option<String>,
    /// Trình duyệt ở máy này đang chạy.
    running: bool,
    looking: bool,
}

impl Global for Plugins {}

/// Việc chỉ cửa sổ chính làm được: bảo daemon đóng trình duyệt đang chạy.
pub struct Changed {
    pub id: String,
    /// Vừa gỡ, chứ không phải vừa cài.
    pub gone: bool,
}
struct Bell;
impl EventEmitter<Changed> for Bell {}
struct Ring(Entity<Bell>);
impl Global for Ring {}

/// Gọi `then` mỗi khi một plugin vừa được cài, cập nhật hay gỡ.
pub fn on_change(cx: &mut App, mut then: impl FnMut(&Changed, &mut App) + 'static) -> Subscription {
    let bell = cx.global::<Ring>().0.clone();
    cx.subscribe(&bell, move |_, changed, cx| then(changed, cx))
}

/// Trình duyệt vừa mở hay vừa đóng.
pub fn set_running(running: bool, cx: &mut App) {
    let own = cx.global_mut::<Plugins>();
    own.running = running;
    if !running {
        own.renewed = None;
    }
}

pub fn has(id: &str, cx: &App) -> bool {
    cx.global::<Plugins>().now.contains_key(id)
}

/// Cách gọi chương trình của plugin; `None` là chưa cài.
pub fn command(id: &str, cx: &App) -> Option<std::process::Command> {
    let own = cx.global::<Plugins>();
    own.now.get(id).map(|now| now.command(&own.paths))
}

impl Plugins {
    pub fn to_fetch(&self, offer: &Offer) -> u64 {
        offer.to_fetch(&self.paths)
    }
}

fn all_installed(paths: &Paths, offers: &[Offer]) -> HashMap<String, Installed> {
    // Mất mạng thì danh sách chưa có plugin Office, nhưng bản đã cài vẫn phải dùng được.
    let known = [BROWSER, OFFICE].into_iter().chain(offers.iter().map(|o| o.id.as_str()));
    known.filter_map(|id| Some((id.to_owned(), installed(paths, id)?))).collect()
}

pub fn start(paths: Paths, cx: &mut App) {
    // Bản nằm trong app có ngay, không phải chờ mạng.
    let offers = offers(fresh::version(), false);
    let now = all_installed(&paths, &offers);
    let bell = cx.new(|_| Bell);
    cx.set_global(Ring(bell));
    cx.set_global(Plugins {
        paths,
        offers,
        now,
        doing: HashMap::new(),
        renewed: None,
        running: false,
        looking: false,
    });
    cx.spawn(async move |cx| {
        let mut last: Option<SystemTime> = None;
        cx.background_executor().timer(Duration::from_secs(4)).await;
        loop {
            // Như phần cập nhật app: tính theo đồng hồ thật, máy ngủ dậy thì hỏi ngay.
            if last.is_none_or(|at| at.elapsed().is_ok_and(|gone| gone >= EVERY)) {
                last = Some(SystemTime::now());
                cx.update(look);
            }
            cx.background_executor().timer(Duration::from_secs(60)).await;
        }
    })
    .detach();
}

/// Hỏi có gì mới; plugin đã cài mà có bản mới thì tự lên.
pub fn look(cx: &mut App) {
    let own = cx.global_mut::<Plugins>();
    if std::mem::replace(&mut own.looking, true) {
        return;
    }
    let auto = cx.global::<fresh::Updates>().auto;
    let work = cx.background_spawn(async move { offers(fresh::version(), true) });
    cx.spawn(async move |cx| {
        let found = work.await;
        cx.update(|cx| {
            let own = cx.global_mut::<Plugins>();
            own.looking = false;
            own.now = all_installed(&own.paths, &found);
            own.offers = found;
            let fresher = |o: &&Offer| own.now.get(&o.id).is_some_and(|now| o.is_fresher_than(now));
            let ready: Vec<_> = own.offers.iter().filter(fresher).map(|o| o.id.clone()).collect();
            for id in ready.iter().filter(|_| auto) {
                bring(id, cx);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn bring(id: &str, cx: &mut App) {
    let own = cx.global_mut::<Plugins>();
    let Some(offer) = own.offers.iter().find(|o| o.id == id).cloned() else { return };
    if matches!(own.doing.get(id), Some(Doing::Loading(..))) {
        return;
    }
    let (paths, id) = (own.paths.clone(), id.to_owned());
    let renewing = own.now.contains_key(&id);
    own.doing.insert(id.clone(), Doing::Loading(0, 0));
    cx.refresh_windows();
    let (tx, rx) = async_channel::unbounded();
    let work = cx.background_spawn(async move {
        let mut told = 0;
        install(&paths, &offer, |got, whole| {
            if got == 0 || got == whole || got - told > whole / 100 {
                told = got;
                let _ = tx.try_send(Doing::Loading(got, whole));
            }
        })
    });
    cx.spawn(async move |cx| {
        while let Ok(doing) = rx.recv().await {
            cx.update(|cx| {
                cx.global_mut::<Plugins>().doing.insert(id.clone(), doing);
                cx.refresh_windows();
            });
        }
        let done = work.await;
        cx.update(|cx| {
            let own = cx.global_mut::<Plugins>();
            match done {
                Ok(now) => {
                    own.doing.remove(&id);
                    own.now.insert(id.clone(), now);
                    // Chưa mở thì lần mở tới tự dùng bản mới, không cần nhắc.
                    if renewing && own.running && id == BROWSER {
                        own.renewed = Some(id.clone());
                    } else {
                        ring(id, cx);
                    }
                }
                Err(why) => drop(own.doing.insert(id, Doing::Failed(why))),
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn ring(id: String, cx: &mut App) {
    let gone = !has(&id, cx);
    let bell = cx.global::<Ring>().0.clone();
    bell.update(cx, |_, cx| cx.emit(Changed { id, gone }));
}

/// Dùng ngay bản vừa cập nhật.
pub fn renew(cx: &mut App) {
    if let Some(id) = cx.global_mut::<Plugins>().renewed.take() {
        ring(id, cx);
        cx.refresh_windows();
    }
}

/// `data` là xoá luôn đăng nhập và lịch sử. Báo cho cửa sổ chính đóng chương trình trước, rồi mới xoá file.
pub fn drop_it(id: &str, data: bool, cx: &mut App) {
    let own = cx.global_mut::<Plugins>();
    own.now.remove(id);
    own.doing.remove(id);
    let (paths, name) = (own.paths.clone(), id.to_owned());
    ring(name.clone(), cx);
    let work = cx.background_spawn(async move {
        // Chờ trình duyệt ghi xong và thoát: Windows không cho xoá file đang chạy.
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(500));
            if remove(&paths, &name, data).is_ok() {
                return Ok(());
            }
        }
        remove(&paths, &name, data)
    });
    let id = id.to_owned();
    cx.spawn(async move |cx| {
        let done = work.await;
        cx.update(|cx| {
            if let Err(why) = done.or_else(|e| {
                let own = cx.global::<Plugins>();
                if installed(&own.paths, &id).is_none() { Ok(()) } else { Err(e) }
            }) {
                cx.global_mut::<Plugins>().doing.insert(id, Doing::Failed(t!("Could not remove it: {why}")));
            }
            cx.refresh_windows();
        });
    })
    .detach();
    cx.refresh_windows();
}

/// Danh sách plugin viết tiếng Anh; plugin nào app đã biết thì có bản dịch sẵn.
pub fn name(offer: &Offer) -> String {
    match offer.id.as_str() {
        BROWSER => t!("Browser").into(),
        OFFICE => "Office".into(),
        _ => offer.name.clone(),
    }
}

pub fn summary(offer: &Offer) -> String {
    if offer.id == BROWSER {
        t!(
            "Open web pages inside X Agents. You and your agents share it, sign-ins work, and developer tools are included."
        )
        .into()
    } else if offer.id == OFFICE {
        t!("See Word, Excel and PowerPoint files inside X Agents, without Office installed. Runs only while a file is opening.").into()
    } else {
        offer.summary.clone()
    }
}

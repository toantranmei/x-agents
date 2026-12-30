//! Hỏi và tải bản mới từ GitHub Releases.

use crate::news::{Asset, is_newer};
use crate::{LATEST, News, Place, Res, address, digest, fail, key, patch, swap};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use ureq::http::StatusCode;
use x_agents_lang::t;

/// Bản mới tìm thấy, chưa tải gì ngoài tờ khai.
#[derive(Clone, Debug)]
pub struct Found {
    pub news: News,
    sealed: Vec<u8>,
}

/// Nơi để file. Thử nghiệm thì trỏ sang chỗ khác bằng `X_AGENTS_NOI_TAI`; chữ ký vẫn được kiểm như thường.
pub(crate) fn base() -> Res<String> {
    if let Ok(own) = std::env::var("X_AGENTS_NOI_TAI") {
        return Ok(own.trim_end_matches('/').to_owned());
    }
    let place = address().ok_or(t!("This build has no release source."))?;
    Ok(format!("https://github.com/{place}/releases"))
}

pub(crate) fn agent() -> ureq::Agent {
    // Cùng bộ mã hoá với phần nối máy, khỏi kéo thêm một bộ nữa.
    #[allow(deprecated)]
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(ring);
    // Mạng công ty hay chèn chứng chỉ riêng; họ đặt biến này để các chương trình tin nó.
    let own = std::env::var_os("SSL_CERT_FILE").and_then(|file| std::fs::read(file).ok());
    let own: Vec<_> = own.iter().flat_map(|pem| ureq::tls::parse_pem(pem)).filter_map(Result::ok).collect();
    let own = own.into_iter().filter_map(|item| match item {
        ureq::tls::PemItem::Certificate(one) => Some(one),
        _ => None,
    });
    let own: Vec<_> = own.collect();
    let tls = if own.is_empty() { tls } else { tls.root_certs(ureq::tls::RootCerts::new_with_certs(&own)) };
    let tls = tls.build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .user_agent(concat!("x-agents/", env!("CARGO_PKG_VERSION")));
    config.build().into()
}

/// Mạng rớt giữa chừng thì tải tiếp từ chỗ dở, không làm lại từ đầu.
pub(crate) fn get(agent: &ureq::Agent, url: &str, most: u64, on: impl FnMut(u64)) -> Res<Option<Vec<u8>>> {
    get_in(6, agent, url, most, on)
}

/// Như trên, nhưng thử tối đa `tries` lần. Dành cho việc có thì tốt, không có cũng được.
pub(crate) fn get_in(
    tries: u32,
    agent: &ureq::Agent,
    url: &str,
    most: u64,
    mut on: impl FnMut(u64),
) -> Res<Option<Vec<u8>>> {
    let mut body = Vec::new();
    let mut why = String::new();
    for again in 0..tries {
        if again > 0 {
            std::thread::sleep(Duration::from_millis(400 << again));
        }
        let mut ask = agent.get(url);
        if !body.is_empty() {
            ask = ask.header("Range", format!("bytes={}-", body.len()));
        }
        let mut answer = match ask.call() {
            Ok(answer) => answer,
            Err(e) => {
                why = e.to_string();
                continue;
            }
        };
        match answer.status() {
            StatusCode::OK => body.clear(),
            StatusCode::PARTIAL_CONTENT => {}
            StatusCode::NOT_FOUND => return Ok(None),
            other => {
                why = t!("GitHub answered {other}");
                continue;
            }
        }
        let mut reader = answer.body_mut().as_reader();
        let mut some = [0u8; 64 * 1024];
        loop {
            match reader.read(&mut some) {
                Ok(0) => return Ok(Some(body)),
                Ok(n) => {
                    body.extend_from_slice(&some[..n]);
                    if body.len() as u64 > most {
                        return Err(t!("The download is larger than declared.").into());
                    }
                    on(body.len() as u64);
                }
                Err(e) => {
                    why = e.to_string();
                    break;
                }
            }
        }
    }
    Err(t!("Could not download: {why}"))
}

/// Tải thẳng xuống đĩa. Tắt máy giữa chừng thì lần sau tải tiếp từ chỗ dở. Xong mới đối chiếu dấu của cả file.
pub(crate) fn save(url: &str, to: &Path, size: u64, sha256: &str, mut on: impl FnMut(u64)) -> Res<()> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let sum = || -> Res<String> {
        let mut hash = Sha256::new();
        let mut file = std::fs::File::open(to).map_err(fail)?;
        let mut some = vec![0; 1 << 20];
        while let n @ 1.. = file.read(&mut some).map_err(fail)? {
            hash.update(&some[..n]);
        }
        Ok(crate::news::hex(&hash.finalize()))
    };
    let agent = agent();
    let mut why = String::new();
    for again in 0..8u32 {
        if again > 0 {
            std::thread::sleep(Duration::from_millis(300 << again));
        }
        let mut got = std::fs::metadata(to).map_or(0, |m| m.len());
        if got > size {
            let _ = std::fs::remove_file(to);
            got = 0;
        }
        if got < size {
            let mut ask = agent.get(url);
            if got > 0 {
                ask = ask.header("Range", format!("bytes={got}-"));
            }
            let mut answer = match ask.call() {
                Ok(answer) => answer,
                Err(e) => {
                    why = e.to_string();
                    continue;
                }
            };
            let on_from = match answer.status() {
                StatusCode::OK => 0,
                StatusCode::PARTIAL_CONTENT => got,
                other => {
                    why = t!("the download source answered {other}");
                    continue;
                }
            };
            let mut options = std::fs::OpenOptions::new();
            options.create(true).write(true).append(on_from > 0).truncate(on_from == 0);
            let mut file = options.open(to).map_err(|e| format!("{}: {e}", to.display()))?;
            got = on_from;
            let mut reader = answer.body_mut().with_config().limit(size + 1).reader();
            let mut some = vec![0u8; 256 * 1024];
            loop {
                match reader.read(&mut some) {
                    Ok(0) => break,
                    Ok(n) => {
                        // Hết chỗ trống thì tải lại cũng vô ích.
                        file.write_all(&some[..n]).map_err(|e| t!("Could not write: {e}"))?;
                        got += n as u64;
                        on(got.min(size));
                    }
                    Err(e) => {
                        why = e.to_string();
                        break;
                    }
                }
            }
            if got < size {
                continue;
            }
        }
        if sum()? == sha256 {
            return Ok(());
        }
        why = t!("the download does not match its declared hash").into();
        let _ = std::fs::remove_file(to);
    }
    Err(t!("Could not download: {why}"))
}

/// Có bản mới hơn `now` không. Bản từng làm app sập trên máy này thì bỏ qua.
pub fn look(home: &Path, now: &str) -> Res<Option<Found>> {
    let key = key().ok_or(t!("This build has no release key."))?;
    let url = format!("{}/latest/download/{LATEST}", base()?);
    let Some(sealed) = get(&agent(), &url, 4 << 20, |_| {})? else { return Ok(None) };
    let news = News::open(&sealed, &key)?;
    let wanted = is_newer(&news.version, now) && !swap::is_bad(home, &news.version);
    Ok(wanted.then_some(Found { news, sealed }))
}

/// Một file phải dựng lại.
struct Job {
    /// File cũ và miếng vá của nó.
    patch: Option<(Vec<u8>, Asset)>,
    whole: Asset,
    size: u64,
}

impl Found {
    /// Tổng số byte phải tải, khi đã trừ những gì có sẵn.
    fn plan(&self, place: &Place) -> Res<HashMap<String, Job>> {
        let mut plan = HashMap::new();
        for piece in self.news.pieces()? {
            let old = std::fs::read(place.root.join(&piece.path)).ok();
            let sum = old.as_deref().map(digest).unwrap_or_default();
            if sum == piece.sha256 {
                continue;
            }
            // Miếng vá không nhỏ hơn thì tải nguyên file cho chắc.
            let patch = piece.patches.get(&sum).filter(|p| p.size < piece.whole.size).cloned();
            let what = Job { patch: old.zip(patch), whole: piece.whole.clone(), size: piece.size };
            plan.insert(piece.sha256.clone(), what);
        }
        Ok(plan)
    }
}

/// Tải phần còn thiếu, dựng lại từng file rồi cài. `on` nhận số byte đã tải và tổng số byte.
pub fn bring(place: &Place, home: &Path, found: &Found, mut on: impl FnMut(u64, u64)) -> Res<()> {
    let (agent, plan) = (agent(), found.plan(place)?);
    let mut total: u64 = plan.values().map(|j| j.patch.as_ref().map_or(j.whole.size, |(_, p)| p.size)).sum();
    let from = format!("{}/download/v{}", base()?, found.news.version);
    let mut before = 0;
    let mut fetch = |asset: &Asset, total: u64| {
        let got = get(&agent, &format!("{from}/{}", asset.name), asset.size, |now| on(before + now, total))?;
        before += asset.size;
        got.ok_or_else(|| t!("The release is missing the file {}.", asset.name))
    };
    // Tải và dựng xong hết rồi mới đụng tới bản đang cài.
    let mut ready = HashMap::new();
    for (sum, job) in plan {
        let patched = job.patch.and_then(|(old, asset)| {
            let made = fetch(&asset, total).and_then(|got| patch::apply(&old, &got, job.size, &sum));
            made.inspect_err(|e| eprintln!("patch failed, downloading the whole file: {e}")).ok()
        });
        let file = match patched {
            Some(file) => file,
            None => {
                total = total.max(job.whole.size);
                patch::unpack(&fetch(&job.whole, total)?, job.size, &sum)?
            }
        };
        ready.insert(sum, file);
    }
    swap::install(place, home, &found.news, &found.sealed, |sum| {
        ready
            .get(sum)
            .cloned()
            .ok_or_else(|| fail(t!("The installed version was just changed, please try again.")))
    })
}

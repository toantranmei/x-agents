/// Gắn biểu tượng, manifest và số phiên bản vào file `.exe`, kèm thư viện C++ mà máy người dùng không có sẵn.
/// Được `include!` từ `build.rs` của từng chương trình. `{VERSION}` trong file `.rc` được điền ở đây.
fn stamp(rc: &str, uses: &[&str]) {
    for file in uses.iter().chain([&rc]) {
        println!("cargo::rerun-if-changed={file}");
    }
    let is = |key: &str, value: &str| std::env::var(key).is_ok_and(|v| v == value);
    if !is("CARGO_CFG_TARGET_OS", "windows") || !is("CARGO_CFG_TARGET_ENV", "gnu") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("cargo luôn đặt"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo luôn đặt");
    let numbers = version.split(['-', '+']).next().unwrap_or_default().replace('.', ",");
    let text = std::fs::read_to_string(rc).expect("đọc được file .rc");
    let text = text.replace("{NUMBERS}", &format!("{numbers},0")).replace("{VERSION}", &version);
    let (from, to) = (out.join("dong-dau.rc"), out.join("dong-dau.o"));
    std::fs::write(&from, text).expect("ghi được vào OUT_DIR");
    let tool = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
    let done = std::process::Command::new(tool).args(["-I", "."]).arg(&from).arg("-o").arg(&to).status();
    assert!(done.is_ok_and(|s| s.success()), "{tool} không chạy được");
    println!("cargo::rustc-link-arg-bins={}", to.display());
    // Khi build phải đặt `CXXSTDLIB_x86_64_pc_windows_gnu=` (để trống), xem README.
    let cpp = ["stdc++", "gcc_eh", "gcc", "winpthread", "mingw32", "mingwex", "msvcrt", "kernel32"];
    println!("cargo::rustc-link-arg-bins=-Wl,-Bstatic");
    for lib in cpp {
        println!("cargo::rustc-link-arg-bins=-l{lib}");
    }
}

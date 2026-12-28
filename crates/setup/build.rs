//! Nhúng cả bản phát hành vào một file cài: tờ khai đã ký và các file nén mà `x-agents-dong-goi` vừa làm.

include!("../../scripts/dong-dau-exe.rs");

fn main() {
    println!("cargo::rerun-if-env-changed=X_AGENTS_GOI");
    stamp("setup.rc", &["../may-nha/may-nha.manifest", "../app/bieu-tuong/x-agents.ico"]);
    let mut list = String::from("pub const FILES: &[(&str, &[u8])] = &[\n");
    if let Some(dir) = std::env::var_os("X_AGENTS_GOI") {
        println!("cargo::rerun-if-changed={}", dir.to_string_lossy());
        let mut files: Vec<_> = std::fs::read_dir(&dir).expect("đọc được X_AGENTS_GOI").flatten().collect();
        files.sort_by_key(std::fs::DirEntry::file_name);
        for file in files {
            let (name, path) = (file.file_name(), file.path().canonicalize().expect("đường dẫn thật"));
            list += &format!("    ({:?}, include_bytes!({:?})),\n", name.to_string_lossy(), path);
        }
    }
    list += "];\n";
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("cargo luôn đặt"));
    std::fs::write(out.join("goi.rs"), list).expect("ghi được vào OUT_DIR");
}

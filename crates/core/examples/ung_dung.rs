//! In ra các app mà trang Ổ đĩa thấy, để so với danh sách của hệ điều hành.

fn main() {
    let home = x_agents_core::os::home().expect("không có thư mục nhà");
    for app in x_agents_core::disk::apps::all(&home, x_agents_core::status::now()) {
        println!("{:>8} MB  {}  {:?}", app.total() / 1_000_000, app.name, app.path);
        app.pieces.iter().for_each(|p| println!("{:>12} MB  {}", p.bytes / 1_000_000, p.path.display()));
    }
}

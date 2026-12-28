//! x-agents đang được cài ở đâu.

use crate::{News, Res, SHEET, at};
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// File chỉ có trong bản phát hành, ghi số phiên bản. Bản tự build không có nên không bao giờ bị đụng vào.
pub const MARK: &str = "ban.txt";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// `x-agents.app` trên macOS, thư mục chứa các file trên hệ khác.
    pub root: PathBuf,
}

impl Place {
    /// Tìm từ file đang chạy đi lên.
    pub fn own() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        exe.ancestors()
            .skip(1)
            .take(4)
            .map(|root| Self { root: root.to_owned() })
            .find(|p| p.version().is_some())
    }

    pub fn is_bundle(&self) -> bool {
        self.root.extension().is_some_and(|e| e == "app")
    }

    pub fn mark(&self) -> &'static str {
        if self.is_bundle() { "Contents/Resources/ban.txt" } else { MARK }
    }

    /// Phiên bản đang nằm trên đĩa. Khác bản đang chạy nghĩa là đã cập nhật mà chưa mở lại.
    pub fn version(&self) -> Option<String> {
        std::fs::read_to_string(self.root.join(self.mark())).ok().map(|v| v.trim().to_owned())
    }

    /// Đọc một file và chỉ trả về nếu đúng là file người phát hành đã ký. Để dịch vụ chạy quyền hệ thống dùng
    /// được file nằm ở chỗ người thường sửa được.
    pub fn trusted(&self, path: &str, key: &[u8; 32]) -> Res<(News, Vec<u8>)> {
        let sheet = self.root.join(SHEET);
        let news = News::open(&std::fs::read(&sheet).map_err(at(&sheet))?, key)?;
        let piece = news
            .pieces()?
            .iter()
            .find(|p| p.path == path)
            .ok_or(t!("The manifest does not have this file."))?;
        let file = self.root.join(Path::new(path));
        let bytes = std::fs::read(&file).map_err(at(&file))?;
        if crate::digest(&bytes) != piece.sha256 {
            return Err(t!("{path} does not match the manifest."));
        }
        Ok((news, bytes))
    }
}

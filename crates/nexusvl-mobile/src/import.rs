//! (`MobileCore::import_file`). 
//! : ""(`RemoteHub` , , , ), " / ". 
//! , :. App (""). 

use crate::{MobileAsset, MobileCore, MobileError};
use nexusvl_core::library::NewAsset;
use nexusvl_core::tr;
use std::path::{Path, PathBuf};

/// (: , , MP4 / M4A )
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct ImportInfo {
    pub title: Option<String>,
 /// video / audio / image; 
    pub kind: Option<String>,
    pub description: String,
 /// 
    pub source_url: String,
 /// 
    pub page_url: String,
 /// (, ; )
    pub site: String,
    pub uploader: String,
 /// MP4 / MP3......; 
    pub format: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
 /// 
    pub duration: Option<f64>,
    pub tags: Vec<String>,
 /// (): , 
    pub thumb_path: Option<String>,
    pub live: bool,
}

fn err(msg: String) -> MobileError {
    crate::types::to_mobile(&nexusvl_core::errors::coded("import", msg), "")
}

impl MobileCore {
 /// `import_file` (RemoteHub )
    pub(crate) fn import_path(&self, path: &Path, info: ImportInfo) -> Result<MobileAsset, MobileError> {
        let meta = std::fs::metadata(path).map_err(|_| err(tr!("The file to import is no longer there")))?;
        if !meta.is_file() {
            return Err(err(tr!("That's not a file, so it can't be imported")));
        }
 // : (, )
        if let Some(a) = self.core.lib.by_path(path)? {
            return Ok(MobileAsset::from(&a));
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_string();
        let kind = info.kind.filter(|k| matches!(k.as_str(), "video" | "audio" | "image")).unwrap_or_else(|| match nexusvl_core::detect::media_kind_of_ext(&ext) {
            k @ ("video" | "audio" | "image") => k.to_string(),
            _ => "video".to_string(),
        });
 // MP4 / M4A , ( ffprobe), 
        let probed = nexusvl_core::engine::remux::mp4_info(path);
        let title = info.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
        let thumb = info.thumb_path.as_deref().map(Path::new).filter(|p| p.is_file()).and_then(|src| {
            let dst: PathBuf = self.core.paths.thumbs.join(format!("import-{}.jpg", nexusvl_core::util::url_key(&path.display().to_string())));
            std::fs::create_dir_all(&self.core.paths.thumbs).ok()?;
            std::fs::copy(src, &dst).ok().map(|_| dst)
        });
        let a = NewAsset {
            kind,
            title,
            description: info.description,
            source_url: info.source_url,
            page_url: info.page_url,
            site: info.site,
            uploader: info.uploader,
            path: path.to_path_buf(),
            format: info.format.filter(|f| !f.is_empty()).unwrap_or_else(|| ext.to_uppercase()),
            width: info.width.or(probed.as_ref().and_then(|p| p.width)),
            height: info.height.or(probed.as_ref().and_then(|p| p.height)),
            duration: info.duration.or(probed.as_ref().and_then(|p| p.duration)),
            size: meta.len(),
            thumb,
            tags: info.tags,
            parent_id: None,
            live: info.live,
        };
        let id = self.core.lib.add(&a)?;
        self.core.emit_library();
        let asset = self.core.lib.get(id)?.ok_or_else(|| err(tr!("The file to import is no longer there")))?;
        Ok(MobileAsset::from(&asset))
    }
}

#[uniffi::export]
impl MobileCore {
 /// (, ),.. 
 /// `CoreListener.on_library`
    pub fn import_file(&self, path: String, info: ImportInfo) -> Result<MobileAsset, MobileError> {
        self.import_path(Path::new(&path), info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InitOptions, LibraryQuery, Platform};

    #[test]
    fn import_keeps_info_and_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let core = {
            let _g = crate::tests::lang_lock();
            MobileCore::new(InitOptions {
                data_dir: d.path().join("data").display().to_string(),
                downloads_dir: d.path().join("dl").display().to_string(),
                platform: Platform::IosStore,
                language: "zh-CN".into(),
                native_lib_dir: None,
            })
            .unwrap()
        };
        let f = d.path().join("saved/sintel.mp4");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, vec![7u8; 1234]).unwrap();
        let cover = d.path().join("cover.jpg");
        std::fs::write(&cover, b"jpeg").unwrap();
        let info = ImportInfo {
 title: Some("Sintel ".into()),
            source_url: "https://download.blender.org/durian/trailer/sintel_trailer-480p.mp4".into(),
            page_url: "https://durian.blender.org/".into(),
 site: "".into(),
            uploader: "Blender".into(),
            format: Some("MP4".into()),
            width: Some(854),
            height: Some(480),
            duration: Some(52.2),
 tags: vec!["".into()],
            thumb_path: Some(cover.display().to_string()),
            ..Default::default()
        };
        let a = core.import_file(f.display().to_string(), info.clone()).unwrap();
 assert_eq!((a.kind.as_str(), a.title.as_str(), a.bytes, a.width, a.duration), ("video", "Sintel ", 1234, Some(854), Some(52.2)));
 assert_eq!((a.url.as_str(), a.uploader.as_str(), a.tags.clone()), (info.source_url.as_str(), "Blender", vec!["".to_string()]));
        assert_eq!(a.path, f.display().to_string());
 // , 
        let t = PathBuf::from(a.thumb.clone().unwrap());
        std::fs::remove_file(&cover).unwrap();
        assert!(t.is_file() && t.starts_with(d.path().join("data")));
 // : 
        let again = core.import_file(f.display().to_string(), ImportInfo::default()).unwrap();
        assert_eq!(again.id, a.id);
        assert_eq!(core.library(LibraryQuery::default()).unwrap().total, 1);
 // : , 
 let mp3 = d.path().join("saved/.mp3");
        std::fs::write(&mp3, b"x").unwrap();
        let b = core.import_file(mp3.display().to_string(), ImportInfo::default()).unwrap();
 assert_eq!((b.kind.as_str(), b.title.as_str(), b.format.as_str()), ("audio", "", "MP3"));
 // 
        let e = core.import_file(d.path().join("nope.mp4").display().to_string(), ImportInfo::default()).unwrap_err();
        assert_eq!(e.detail().code, "import");
    }
}

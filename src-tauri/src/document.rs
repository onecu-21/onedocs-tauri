//! 연 문서와 그 쪽을 그리는 일. 화면(웹뷰)과는 쪽 크기, 쪽 그림(PNG나 SVG), docx의 HTML만 주고받는다.

use std::{
    io::{Cursor, Read},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};

use serde::Serialize;

use crate::{docx, pdf};

/// 한 파일의 최대 크기.
pub const FILE_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Pdf,
    Hwp,
    Docx,
}

/// 내용으로 파일 종류를 알아낸다. Android에서 고른 파일은 이름에 확장자가 없을 때가 많다.
pub fn detect(bytes: &[u8]) -> Option<Kind> {
    if bytes.starts_with(b"%PDF") || bytes.get(..1024).is_some_and(|head| find(head, b"%PDF-")) {
        return Some(Kind::Pdf);
    }
    // HWP 5: OLE 복합 문서.
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Some(Kind::Hwp);
    }
    if bytes.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        if archive.by_name("word/document.xml").is_ok() {
            return Some(Kind::Docx);
        }
        let hwpx = archive.by_name("mimetype").ok().and_then(|mut file| {
            let mut text = String::new();
            file.read_to_string(&mut text).ok()?;
            Some(text.contains("hwp"))
        });
        if hwpx == Some(true) || archive.by_name("Contents/content.hpf").is_ok() {
            return Some(Kind::Hwp);
        }
    }
    None
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// 쪽 크기 (CSS 픽셀, 96 DPI).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// 화면에 넘기는 연 문서의 정보.
#[derive(Debug, Serialize)]
pub struct Opened {
    pub kind: Kind,
    /// PDF와 한글 문서의 쪽들. docx는 비어 있다.
    pub pages: Vec<Size>,
    /// docx를 바꾼 HTML.
    pub html: Option<String>,
}

pub enum Document {
    Pdf(pdf::Pdf),
    Hwp(Box<rhwp::DocumentCore>),
    Docx,
}

fn guard<T>(what: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(format!("{what} 중에 오류가 났습니다")))
}

impl Document {
    pub fn open(bytes: Vec<u8>) -> Result<(Self, Opened), String> {
        if bytes.len() > FILE_LIMIT {
            return Err("파일이 너무 큽니다".into());
        }
        let kind = detect(&bytes).ok_or("PDF, 한글(hwp, hwpx), docx 파일만 열 수 있습니다")?;
        guard("문서를 여는", || match kind {
            Kind::Pdf => {
                let document = pdf::Pdf::open(Arc::new(bytes))?;
                let pages = document.sizes();
                if pages.is_empty() {
                    return Err("쪽이 없는 PDF입니다".into());
                }
                Ok((
                    Self::Pdf(document),
                    Opened {
                        kind,
                        pages,
                        html: None,
                    },
                ))
            }
            Kind::Hwp => {
                let core = rhwp::DocumentCore::from_bytes(&bytes)
                    .map_err(|e| format!("한글 문서를 읽지 못했습니다: {e}"))?;
                let pages = hwp_sizes(&core)?;
                Ok((
                    Self::Hwp(Box::new(core)),
                    Opened {
                        kind,
                        pages,
                        html: None,
                    },
                ))
            }
            Kind::Docx => {
                let html = docx::to_html(&bytes)?;
                Ok((
                    Self::Docx,
                    Opened {
                        kind,
                        pages: Vec::new(),
                        html: Some(html),
                    },
                ))
            }
        })
    }

    /// 쪽 그림. PDF는 PNG, 한글 문서는 SVG다. `scale`은 CSS 픽셀 하나에 대응하는 그림 픽셀 수.
    pub fn render(&self, index: usize, scale: f32) -> Result<Vec<u8>, String> {
        guard("쪽을 그리는", || match self {
            Self::Pdf(document) => document.render_png(index, scale),
            Self::Hwp(core) => core
                .render_page_svg_layer_with_profile_native(
                    u32::try_from(index).map_err(|e| e.to_string())?,
                    rhwp::paint::RenderProfile::Print,
                )
                .map(String::into_bytes)
                .map_err(|e| format!("{}쪽을 그리지 못했습니다: {e}", index + 1)),
            Self::Docx => Err("docx에는 쪽 그림이 없습니다".into()),
        })
    }
}

fn hwp_sizes(core: &rhwp::DocumentCore) -> Result<Vec<Size>, String> {
    (0..core.page_count())
        .map(|page| {
            let info = core.get_page_info_native(page).map_err(|e| e.to_string())?;
            let info: serde_json::Value = serde_json::from_str(&info).map_err(|e| e.to_string())?;
            let side = |name: &str| {
                info.get(name)
                    .and_then(serde_json::Value::as_f64)
                    .map(|v| v as f32)
                    .ok_or_else(|| "쪽 크기를 읽지 못했습니다".to_string())
            };
            Ok(Size {
                width: side("width")?,
                height: side("height")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hwp_bytes() -> (Vec<u8>, Vec<u8>) {
        let mut core = rhwp::DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "OneDocs 한글 시험")
            .unwrap();
        (
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        )
    }

    #[test]
    fn detects_kinds_from_contents() {
        let (hwp, hwpx) = hwp_bytes();
        assert_eq!(detect(&hwp), Some(Kind::Hwp));
        assert_eq!(detect(&hwpx), Some(Kind::Hwp));
        assert_eq!(detect(&pdf::tests::sample(1)), Some(Kind::Pdf));
        assert_eq!(detect(&docx::tests::sample()), Some(Kind::Docx));
        assert_eq!(detect(b"hello"), None);
        assert_eq!(detect(b"PK\x03\x04broken"), None);
    }

    #[test]
    fn opens_and_renders_each_kind() {
        let (hwp, hwpx) = hwp_bytes();
        for bytes in [hwp, hwpx] {
            let (document, opened) = Document::open(bytes).unwrap();
            assert_eq!(opened.kind, Kind::Hwp);
            assert_eq!(opened.pages.len(), 1);
            // A4를 96 DPI로.
            assert!((opened.pages[0].width - 793.7).abs() < 2.);
            let svg = String::from_utf8(document.render(0, 1.).unwrap()).unwrap();
            // 글자는 한 자씩 그려지므로 그림의 틀과 글자 요소만 확인한다.
            assert!(svg.contains("<svg") && svg.contains("<text"), "{svg}");
            assert!(document.render(5, 1.).is_err());
        }

        let (document, opened) = Document::open(pdf::tests::sample(2)).unwrap();
        assert_eq!(opened.kind, Kind::Pdf);
        assert_eq!(opened.pages.len(), 2);
        let png = document.render(1, 2.).unwrap();
        assert!(png.starts_with(b"\x89PNG"));

        let (_, opened) = Document::open(docx::tests::sample()).unwrap();
        assert_eq!(opened.kind, Kind::Docx);
        assert!(opened.html.unwrap().contains("굵은 글"));

        assert!(Document::open(b"nothing".to_vec()).is_err());
    }
}

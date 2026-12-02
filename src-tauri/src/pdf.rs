//! PDF 쪽을 PNG로 그린다. hayro(순수 Rust)를 쓴다.

use std::{io::Cursor, path::Path, sync::Arc};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{InterpreterSettings, font::FontQuery, hayro_cmap::CidFamily},
    hayro_syntax::{LoadPdfError, Pdf as Parsed},
    vello_cpu::color::palette::css::WHITE,
};
use image::{ImageEncoder, codecs::png::PngEncoder};

use crate::document::Size;

/// 그림 한 변의 최대 픽셀.
const MAX_SIDE: f32 = 4096.;

pub struct Pdf {
    /// 원본 파일. 주석을 넣어 저장할 때 쓴다.
    pub bytes: Arc<Vec<u8>>,
    parsed: Parsed,
    settings: InterpreterSettings,
}

/// 파일에 글꼴이 없는 한글을 그릴 시스템 글꼴: (경로, TTC 안의 번호).
fn korean_font() -> Option<(Arc<Vec<u8>>, u32)> {
    let mut candidates: Vec<(std::path::PathBuf, u32)> = vec![
        // Android: 글꼴 모음의 둘째가 한국어(KR)다.
        ("/system/fonts/NotoSansCJK-Regular.ttc".into(), 1),
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(),
            1,
        ),
    ];
    if let Some(windows) = std::env::var_os("WINDIR") {
        candidates.insert(0, (Path::new(&windows).join("Fonts").join("malgun.ttf"), 0));
    }
    candidates
        .into_iter()
        .find_map(|(path, index)| Some((Arc::new(std::fs::read(path).ok()?), index)))
}

fn settings() -> InterpreterSettings {
    let defaults = InterpreterSettings::default();
    let fallback = defaults.font_resolver.clone();
    let korean = korean_font();
    InterpreterSettings {
        font_resolver: Arc::new(move |query| {
            if let FontQuery::Fallback(font) = query
                && font
                    .character_collection
                    .as_ref()
                    .is_some_and(|c| c.family == CidFamily::AdobeKorea1)
                && let Some((data, index)) = &korean
            {
                return Some((data.clone(), *index));
            }
            fallback(query)
        }),
        ..defaults
    }
}

impl Pdf {
    pub fn open(bytes: Arc<Vec<u8>>) -> Result<Self, String> {
        let parsed = Parsed::new(bytes.clone()).map_err(|error| match error {
            LoadPdfError::Decryption(_) => "암호가 걸린 PDF는 아직 열 수 없습니다".to_string(),
            LoadPdfError::Invalid => "올바른 PDF 파일이 아닙니다".to_string(),
        })?;
        Ok(Self {
            bytes,
            parsed,
            settings: settings(),
        })
    }

    pub fn sizes(&self) -> Vec<Size> {
        self.parsed
            .pages()
            .iter()
            .map(|page| {
                let (width, height) = page.render_dimensions();
                Size {
                    width: width * 96. / 72.,
                    height: height * 96. / 72.,
                }
            })
            .collect()
    }

    /// `scale`은 CSS 픽셀 하나에 대응하는 그림 픽셀 수.
    pub fn render_png(&self, index: usize, scale: f32) -> Result<Vec<u8>, String> {
        let page = self.parsed.pages().get(index).ok_or("없는 쪽입니다")?;
        let (width, height) = page.render_dimensions();
        // 포인트당 픽셀.
        let scale = (scale * 96. / 72.)
            .min(MAX_SIDE / width.max(height).max(1.))
            .max(0.01);
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &self.settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let (w, h) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
        let mut png = Vec::new();
        PngEncoder::new_with_quality(
            Cursor::new(&mut png),
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        )
        .write_image(
            pixmap.data_as_u8_slice(),
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
        Ok(png)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 쪽마다 글자 한 줄과 검은 사각형이 있는 시험용 PDF.
    pub fn sample(pages: usize) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            String::new(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut kids = Vec::new();
        for page in 0..pages {
            let content = format!(
                "0 0 0 rg 20 20 60 60 re f BT /F1 18 Tf 20 150 Td (Page {}) Tj ET",
                page + 1
            );
            let id = objects.len() + 1;
            kids.push(format!("{id} 0 R"));
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                id + 1
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        objects[1] = format!(
            "<< /Type /Pages /Count {pages} /Kids [{}] >>",
            kids.join(" ")
        );
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).bytes());
        }
        let table = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    #[test]
    fn renders_pages_to_png() {
        let pdf = Pdf::open(Arc::new(sample(1))).unwrap();
        assert_eq!(
            pdf.sizes(),
            [Size {
                width: 200. * 96. / 72.,
                height: 300. * 96. / 72.
            }]
        );
        let png = pdf.render_png(0, 1.5).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        // 200pt * 96/72 * 1.5 = 400 픽셀.
        assert_eq!(image.dimensions(), (400, 600));
        // 왼쪽 아래 사각형은 검고, 오른쪽 위는 희다.
        assert_eq!(image.get_pixel(60, 540).0[..3], [0, 0, 0]);
        assert_eq!(image.get_pixel(380, 20).0[..3], [255, 255, 255]);
        assert!(pdf.render_png(3, 1.).is_err());
        assert!(Pdf::open(Arc::new(b"%PDF-broken".to_vec())).is_err());
    }
}

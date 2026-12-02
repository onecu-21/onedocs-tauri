//! PDF에 주석(펜, 형광펜, 글상자)을 넣어 저장한다.
//!
//! `annot`, `edit`, `forms`, `glyphs`는 onedocs(`src/pdf`)의 같은 파일을 옮겨 온 것이다.
//! 바꾼 곳은 `glyphs`의 글꼴 경로(Android의 Noto Sans CJK)뿐이고, 앱에서 쓰지 않는 기능
//! (양식 채우기, 페이지 편집)도 onedocs와 맞추려고 그대로 둔다.
#![allow(dead_code)]

mod annot;
mod edit;
mod forms;
mod glyphs;

use std::sync::Arc;

use serde::Deserialize;

use annot::{Kind, Mark};
use edit::PageRef;

/// CSS 픽셀(96 DPI)을 PDF 포인트로.
const POINT: f32 = 72. / 96.;

/// 화면에서 그린 주석. 좌표는 쪽 왼쪽 위 기준 CSS 픽셀이다.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Input {
    /// `width`는 포인트, `color`는 0xRRGGBB.
    Ink {
        page: usize,
        points: Vec<[f32; 2]>,
        color: u32,
        width: f32,
    },
    /// 왼쪽, 위, 너비, 높이.
    Highlight { page: usize, area: [f32; 4] },
    /// 글상자의 왼쪽 위.
    Text {
        page: usize,
        at: [f32; 2],
        text: String,
    },
}

fn convert(input: &Input, fonts: &Option<glyphs::Fonts>) -> Option<Mark> {
    let point = |[x, y]: [f32; 2]| (x * POINT, y * POINT);
    let (page, kind) = match input {
        Input::Ink {
            page,
            points,
            color,
            width,
        } => {
            if points.is_empty() {
                return None;
            }
            (
                *page,
                Kind::Ink {
                    strokes: vec![points.iter().copied().map(point).collect()],
                    width: width.clamp(0.25, 30.),
                    color: color & 0xff_ffff,
                },
            )
        }
        Input::Highlight { page, area } => {
            let [x, y, w, h] = area.map(|v| v * POINT);
            if w.abs() < 1. || h.abs() < 1. {
                return None;
            }
            (
                *page,
                Kind::Highlight([x.min(x + w), y.min(y + h), w.abs(), h.abs()]),
            )
        }
        Input::Text { page, at, text } => {
            let text = text.trim_end();
            if text.is_empty() {
                return None;
            }
            let (x, y) = point(*at);
            // 크기는 글에 맞춘다. 글꼴을 못 읽으면 대강 잡는다.
            let (w, h) = match fonts {
                Some(fonts) => annot::text_size(fonts, text),
                None => {
                    let lines = text.lines().count().max(1) as f32;
                    let widest = text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32;
                    (
                        widest * annot::TEXT_SIZE + 4.,
                        lines * annot::TEXT_SIZE * 1.4 + 4.,
                    )
                }
            };
            (
                *page,
                Kind::Text {
                    area: [x, y, w, h],
                    text: text.to_string(),
                    turn: 0,
                },
            )
        }
    };
    Some(Mark {
        id: 0,
        source: 0,
        page,
        kind,
    })
}

/// 원본 PDF에 주석을 넣은 새 PDF. `pages`는 원본의 쪽 수다.
pub fn save(bytes: &Arc<Vec<u8>>, pages: usize, inputs: &[Input]) -> Result<Vec<u8>, String> {
    edit::check(bytes, pages)?;
    let fonts = inputs
        .iter()
        .any(|i| matches!(i, Input::Text { .. }))
        .then(|| glyphs::Fonts::system().ok())
        .flatten();
    let marks: Vec<Mark> = inputs
        .iter()
        .filter(|i| match i {
            Input::Ink { page, .. } | Input::Highlight { page, .. } | Input::Text { page, .. } => {
                *page < pages
            }
        })
        .filter_map(|i| convert(i, &fonts))
        .enumerate()
        .map(|(index, mark)| Mark {
            id: index as u64 + 1,
            ..mark
        })
        .collect();
    let list: Vec<PageRef> = (0..pages)
        .map(|page| PageRef {
            source: 0,
            page,
            turn: 0,
        })
        .collect();
    edit::assemble(std::slice::from_ref(bytes), &list, &marks, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf;

    #[test]
    fn saves_ink_highlight_and_text() {
        let original = Arc::new(pdf::tests::sample(2));
        let inputs = vec![
            Input::Ink {
                page: 1,
                points: vec![[20., 20.], [120., 120.]],
                color: 0xd32f2f,
                width: 5.,
            },
            Input::Highlight {
                page: 0,
                area: [10., 10., 100., 20.],
            },
            Input::Text {
                page: 0,
                at: [30., 200.],
                text: "메모 OneDocs".into(),
            },
            // 그릴 것이 없거나 없는 쪽의 주석은 버린다.
            Input::Ink {
                page: 1,
                points: vec![],
                color: 0,
                width: 1.,
            },
            Input::Highlight {
                page: 7,
                area: [0., 0., 50., 50.],
            },
        ];
        let saved = save(&original, 2, &inputs).unwrap();
        let text = String::from_utf8_lossy(&saved);
        assert!(text.contains("/Ink") && text.contains("/Highlight") && text.contains("/FreeText"));

        // 다시 열어 그리면 둘째 쪽의 대각선이 빨갛다.
        let reopened = pdf::Pdf::open(Arc::new(saved)).unwrap();
        assert_eq!(reopened.sizes().len(), 2);
        let png = reopened.render_png(1, 1.).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        let [r, g, b, _] = image.get_pixel(70, 70).0;
        assert!(r > 150 && g < 100 && b < 100, "{r} {g} {b}");
    }

    #[test]
    fn rejects_broken_pdf() {
        assert!(save(&Arc::new(b"%PDF-broken".to_vec()), 1, &[]).is_err());
    }
}

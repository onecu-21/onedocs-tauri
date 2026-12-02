//! 편집 화면의 내용을 docx로 만든다.
//!
//! 화면(웹뷰)은 편집한 HTML을 문단, 글자 구간, 표, 그림으로 이루어진 간단한 모델로 바꿔 보내고,
//! 여기서 그 모델로 새 docx 패키지를 쓴다. 원본 docx의 머리글, 각주, 스타일 같은 정보는
//! 화면에 없으므로 남지 않는다.

use std::io::{Cursor, Write};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Block {
    Paragraph {
        /// "h1", "h2", "h3" 또는 없음(본문).
        #[serde(default)]
        style: Option<String>,
        /// "left", "center", "right", "justify"
        #[serde(default)]
        align: Option<String>,
        #[serde(default)]
        runs: Vec<Run>,
    },
    /// 행 → 칸 → 칸 안의 블록.
    Table { rows: Vec<Vec<Vec<Block>>> },
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// 포인트.
    pub size: Option<f32>,
    /// "RRGGBB"
    pub color: Option<String>,
    /// 이 구간 뒤의 줄바꿈.
    #[serde(rename = "break")]
    pub line_break: bool,
    pub image: Option<Image>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Image {
    /// data URI (data:image/png;base64,...)
    pub data: String,
    /// CSS 픽셀.
    pub width: f32,
    pub height: f32,
}

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
/// CSS 픽셀 하나의 EMU.
const EMU: f32 = 9525.;

struct Media {
    /// (파일 이름, 내용)
    files: Vec<(String, Vec<u8>)>,
}

/// XML에 쓸 수 없는 문자를 빼고 특수 문자를 바꾼다.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(ch),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

fn is_hex_color(color: &str) -> bool {
    color.len() == 6 && color.chars().all(|c| c.is_ascii_hexdigit())
}

fn decode_image(data: &str) -> Option<(&'static str, Vec<u8>)> {
    let rest = data.strip_prefix("data:")?;
    let (mime, payload) = rest.split_once(";base64,")?;
    let extension = match mime {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        _ => return None,
    };
    Some((extension, STANDARD.decode(payload.trim()).ok()?))
}

fn run(run: &Run, out: &mut String, media: &mut Media) {
    if let Some(image) = &run.image
        && let Some((extension, bytes)) = decode_image(&image.data)
    {
        {
            media
                .files
                .push((format!("image{}.{extension}", media.files.len() + 1), bytes));
            let number = media.files.len();
            let (cx, cy) = (
                (image.width.max(1.) * EMU) as u64,
                (image.height.max(1.) * EMU) as u64,
            );
            out.push_str(&format!(
                r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{number}" name="그림 {number}"/><a:graphic xmlns:a="{A}"><a:graphicData uri="{PIC}"><pic:pic xmlns:pic="{PIC}"><pic:nvPicPr><pic:cNvPr id="{number}" name="그림 {number}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rImage{number}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
            ));
        }
    }
    let mut properties = String::new();
    if run.bold {
        properties.push_str("<w:b/>");
    }
    if run.italic {
        properties.push_str("<w:i/>");
    }
    if run.strike {
        properties.push_str("<w:strike/>");
    }
    if let Some(color) = run.color.as_deref().filter(|c| is_hex_color(c)) {
        properties.push_str(&format!(
            r#"<w:color w:val="{}"/>"#,
            color.to_ascii_uppercase()
        ));
    }
    if let Some(size) = run.size.filter(|s| s.is_finite() && *s >= 1. && *s <= 400.) {
        properties.push_str(&format!(
            r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#,
            (size * 2.).round() as u32
        ));
    }
    if run.underline {
        properties.push_str(r#"<w:u w:val="single"/>"#);
    }
    let properties = if properties.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{properties}</w:rPr>")
    };
    // 탭과 줄바꿈은 따로 된 요소로 쓴다.
    let text = run.text.replace("\r\n", "\n");
    let mut pieces = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            pieces.push("<w:br/>".to_string());
        }
        for (part, segment) in line.split('\t').enumerate() {
            if part > 0 {
                pieces.push("<w:tab/>".to_string());
            }
            if !segment.is_empty() {
                pieces.push(format!(
                    r#"<w:t xml:space="preserve">{}</w:t>"#,
                    escape(segment)
                ));
            }
        }
    }
    if run.line_break {
        pieces.push("<w:br/>".to_string());
    }
    if !pieces.is_empty() {
        out.push_str(&format!("<w:r>{properties}{}</w:r>", pieces.concat()));
    }
}

fn block(block: &Block, out: &mut String, media: &mut Media) {
    match block {
        Block::Paragraph { style, align, runs } => {
            let mut properties = String::new();
            let style = match style.as_deref() {
                Some("h1") => Some("Heading1"),
                Some("h2") => Some("Heading2"),
                Some("h3") => Some("Heading3"),
                _ => None,
            };
            if let Some(style) = style {
                properties.push_str(&format!(r#"<w:pStyle w:val="{style}"/>"#));
            }
            let align = match align.as_deref() {
                Some("center") => Some("center"),
                Some("right" | "end") => Some("right"),
                Some("justify") => Some("both"),
                _ => None,
            };
            if let Some(align) = align {
                properties.push_str(&format!(r#"<w:jc w:val="{align}"/>"#));
            }
            out.push_str("<w:p>");
            if !properties.is_empty() {
                out.push_str(&format!("<w:pPr>{properties}</w:pPr>"));
            }
            for item in runs {
                run(item, out, media);
            }
            out.push_str("</w:p>");
        }
        Block::Table { rows } => {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            if columns == 0 {
                return;
            }
            out.push_str(concat!(
                r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders>"#,
                r#"<w:top w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"<w:left w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"<w:right w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"<w:insideH w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"<w:insideV w:val="single" w:sz="4" w:space="0" w:color="808080"/>"#,
                r#"</w:tblBorders></w:tblPr><w:tblGrid>"#
            ));
            // A4 본문 너비(9026 트윕)를 열 수로 나눈다.
            let width = 9026 / columns;
            for _ in 0..columns {
                out.push_str(&format!(r#"<w:gridCol w:w="{width}"/>"#));
            }
            out.push_str("</w:tblGrid>");
            for row in rows {
                out.push_str("<w:tr>");
                for index in 0..columns {
                    // 모자란 칸은 빈 칸으로 채워 격자를 맞춘다.
                    out.push_str(&format!(
                        r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>"#
                    ));
                    let cell = row.get(index).map(Vec::as_slice).unwrap_or_default();
                    for inner in cell {
                        self::block(inner, out, media);
                    }
                    // 칸은 문단으로 끝나야 한다.
                    if !matches!(cell.last(), Some(Block::Paragraph { .. })) {
                        out.push_str("<w:p/>");
                    }
                    out.push_str("</w:tc>");
                }
                out.push_str("</w:tr>");
            }
            out.push_str("</w:tbl>");
        }
    }
}

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="맑은 고딕" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="ko-KR"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="36"/><w:szCs w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="200" w:after="100"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="30"/><w:szCs w:val="30"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="80"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style>
</w:styles>"#;

/// 블록들로 docx 파일을 만든다.
pub fn write(blocks: &[Block]) -> Result<Vec<u8>, String> {
    let mut media = Media { files: Vec::new() };
    let mut body = String::new();
    for item in blocks {
        block(item, &mut body, &mut media);
    }
    // 본문은 문단으로 끝나야 한다.
    if !matches!(blocks.last(), Some(Block::Paragraph { .. })) {
        body.push_str("<w:p/>");
    }
    let document = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:document xmlns:w="{w}" xmlns:r="{r}" xmlns:wp="{wp}" xmlns:a="{a}" xmlns:pic="{pic}"><w:body>{body}"#,
            r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>"#,
            r#"<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>"#,
            r#"</w:sectPr></w:body></w:document>"#
        ),
        w = W,
        r = R,
        wp = WP,
        a = A,
        pic = PIC,
        body = body
    );
    roxmltree::Document::parse(&document).map_err(|e| format!("문서를 만들지 못했습니다: {e}"))?;

    let mut relations = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );
    for (index, (name, _)) in media.files.iter().enumerate() {
        relations.push_str(&format!(
            r#"<Relationship Id="rImage{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#,
            index + 1
        ));
    }
    relations.push_str("</Relationships>");

    let content_types = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Default Extension="png" ContentType="image/png"/>"#,
        r#"<Default Extension="jpeg" ContentType="image/jpeg"/>"#,
        r#"<Default Extension="gif" ContentType="image/gif"/>"#,
        r#"<Default Extension="bmp" ContentType="image/bmp"/>"#,
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
        r#"</Types>"#
    );
    let package_relations = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rDocument" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
        r#"</Relationships>"#
    );

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())
    };
    add("[Content_Types].xml", content_types.as_bytes())?;
    add("_rels/.rels", package_relations.as_bytes())?;
    add("word/document.xml", document.as_bytes())?;
    add("word/styles.xml", STYLES.as_bytes())?;
    add("word/_rels/document.xml.rels", relations.as_bytes())?;
    for (name, bytes) in &media.files {
        add(&format!("word/media/{name}"), bytes)?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document, docx};

    fn text(text: &str) -> Run {
        Run {
            text: text.into(),
            ..Run::default()
        }
    }

    #[test]
    fn writes_a_docx_that_reads_back() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let blocks = vec![
            Block::Paragraph {
                style: Some("h1".into()),
                align: Some("center".into()),
                runs: vec![text("제목 <시험> & 확인")],
            },
            Block::Paragraph {
                style: None,
                align: None,
                runs: vec![
                    Run {
                        text: "굵게".into(),
                        bold: true,
                        color: Some("d32f2f".into()),
                        size: Some(14.),
                        ..Run::default()
                    },
                    Run {
                        text: " 다음\t탭".into(),
                        italic: true,
                        line_break: true,
                        ..Run::default()
                    },
                    text("둘째 줄\u{0007}"),
                    Run {
                        image: Some(Image {
                            data: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
                            width: 50.,
                            height: 50.,
                        }),
                        ..Run::default()
                    },
                ],
            },
            Block::Table {
                rows: vec![
                    vec![vec![Block::Paragraph {
                        style: None,
                        align: None,
                        runs: vec![text("가")],
                    }]],
                    vec![
                        vec![],
                        vec![Block::Paragraph {
                            style: None,
                            align: None,
                            runs: vec![text("나")],
                        }],
                    ],
                ],
            },
        ];
        let bytes = write(&blocks).unwrap();
        assert_eq!(document::detect(&bytes), Some(document::Kind::Docx));
        let html = docx::to_html(&bytes).unwrap();
        assert!(
            html.contains("<h1 style=\"text-align:center\">제목 &lt;시험&gt; &amp; 확인</h1>"),
            "{html}"
        );
        assert!(
            html.contains("font-weight:bold;font-size:14pt;color:#D32F2F;\">굵게"),
            "{html}"
        );
        assert!(
            html.contains("font-style:italic;\"> 다음&emsp;탭<br></span>둘째 줄"),
            "{html}"
        );
        assert!(html.contains("<img src=\"data:image/png;base64,"));
        // 모자란 칸은 빈 칸으로 채운다.
        assert_eq!(html.matches("<td>").count(), 4, "{html}");
    }

    #[test]
    fn empty_document_is_still_valid() {
        let bytes = write(&[]).unwrap();
        assert!(docx::to_html(&bytes).unwrap().contains("<p>&nbsp;</p>"));
    }
}

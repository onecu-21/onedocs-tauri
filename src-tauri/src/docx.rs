//! docx를 화면에 보여 줄 HTML로 바꾼다. 쪽 배치는 웹뷰에 맡기는 간단한 열람용이다.
//!
//! 문단(정렬, 제목), 글자 모양(굵게, 기울임, 밑줄, 취소선, 크기, 색, 형광펜, 위·아래 첨자),
//! 표(가로 병합), 그림, 링크, 줄바꿈과 쪽 나눔을 옮긴다.

use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use roxmltree::Node;
use zip::ZipArchive;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
/// 압축을 푼 파트 하나의 최대 크기.
const PART_LIMIT: u64 = 64 * 1024 * 1024;

struct Context<'a> {
    archive: ZipArchive<Cursor<&'a [u8]>>,
    /// 관계 ID → (대상, 바깥 주소인지)
    relations: HashMap<String, (String, bool)>,
}

fn read_part(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    let mut bytes = Vec::new();
    file.take(PART_LIMIT).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(|n| n.is_element())
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|n| n.tag_name().name() == name)
}

fn value<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute((W, "val"))
}

/// `<w:b/>` 같은 켜고 끄는 속성.
fn on(properties: Option<Node>, name: &str) -> bool {
    properties
        .and_then(|p| child(p, name))
        .is_some_and(|n| !matches!(value(n), Some("0" | "false" | "none")))
}

pub fn to_html(bytes: &[u8]) -> Result<String, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let xml = read_part(&mut archive, "word/document.xml").ok_or("word/document.xml이 없습니다")?;
    let xml = String::from_utf8(xml).map_err(|e| e.to_string())?;
    let relations = read_part(&mut archive, "word/_rels/document.xml.rels")
        .and_then(|rels| String::from_utf8(rels).ok())
        .map(|rels| parse_relations(&rels))
        .unwrap_or_default();
    let document = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
    let body = child(document.root_element(), "body").ok_or("본문이 없습니다")?;
    let mut context = Context { archive, relations };
    let mut out = String::new();
    for node in elements(body) {
        block(node, &mut out, &mut context);
    }
    Ok(out)
}

fn parse_relations(xml: &str) -> HashMap<String, (String, bool)> {
    let Ok(document) = roxmltree::Document::parse(xml) else {
        return HashMap::new();
    };
    elements(document.root_element())
        .filter_map(|n| {
            let external = n.attribute("TargetMode") == Some("External");
            Some((
                n.attribute("Id")?.to_string(),
                (n.attribute("Target")?.to_string(), external),
            ))
        })
        .collect()
}

fn block(node: Node, out: &mut String, context: &mut Context) {
    match node.tag_name().name() {
        "p" => paragraph(node, out, context),
        "tbl" => table(node, out, context),
        // 콘텐츠 컨트롤과 변경 추적의 삽입은 안의 내용을 그대로 보인다.
        "sdt" | "sdtContent" | "ins" | "customXml" => {
            for inner in elements(node) {
                block(inner, out, context);
            }
        }
        _ => {}
    }
}

fn paragraph(node: Node, out: &mut String, context: &mut Context) {
    let properties = child(node, "pPr");
    let style = properties
        .and_then(|p| child(p, "pStyle"))
        .and_then(value)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let tag = match style.as_str() {
        "title" => "h1",
        s if s.starts_with("heading") => match s.trim_start_matches("heading").parse::<u8>() {
            Ok(1) => "h1",
            Ok(2) => "h2",
            Ok(3) => "h3",
            Ok(_) => "h4",
            Err(_) => "p",
        },
        _ => "p",
    };
    let align = properties
        .and_then(|p| child(p, "jc"))
        .and_then(value)
        .and_then(|a| match a {
            "center" => Some("center"),
            "right" | "end" => Some("right"),
            "both" | "distribute" => Some("justify"),
            _ => None,
        });
    let list = properties.and_then(|p| child(p, "numPr")).is_some();

    let mut inner = String::new();
    if list {
        inner.push_str("• ");
    }
    runs(node, &mut inner, context);
    out.push('<');
    out.push_str(tag);
    if let Some(align) = align {
        out.push_str(&format!(" style=\"text-align:{align}\""));
    }
    out.push('>');
    // 빈 문단도 한 줄의 높이를 차지한다.
    if inner.trim().is_empty() {
        inner.push_str("&nbsp;");
    }
    out.push_str(&inner);
    out.push_str(&format!("</{tag}>\n"));
}

/// 문단 안의 글자 구간들.
fn runs(node: Node, out: &mut String, context: &mut Context) {
    for item in elements(node) {
        match item.tag_name().name() {
            "r" => run(item, out, context),
            "hyperlink" => {
                let target = item
                    .attribute((R, "id"))
                    .and_then(|id| context.relations.get(id))
                    .filter(|(_, external)| *external)
                    .map(|(target, _)| target.clone())
                    .filter(|t| {
                        let lower = t.to_ascii_lowercase();
                        lower.starts_with("http://")
                            || lower.starts_with("https://")
                            || lower.starts_with("mailto:")
                    });
                let mut inner = String::new();
                runs(item, &mut inner, context);
                match target {
                    Some(href) => {
                        out.push_str(&format!("<a href=\"{}\">{inner}</a>", escape(&href)))
                    }
                    None => out.push_str(&inner),
                }
            }
            "ins" | "smartTag" | "sdt" | "sdtContent" | "fldSimple" | "customXml" => {
                runs(item, out, context)
            }
            _ => {}
        }
    }
}

fn run(node: Node, out: &mut String, context: &mut Context) {
    let properties = child(node, "rPr");
    let mut style = String::new();
    if on(properties, "b") {
        style.push_str("font-weight:bold;");
    }
    if on(properties, "i") {
        style.push_str("font-style:italic;");
    }
    let mut lines = Vec::new();
    if on(properties, "u") {
        lines.push("underline");
    }
    if on(properties, "strike") || on(properties, "dstrike") {
        lines.push("line-through");
    }
    if !lines.is_empty() {
        style.push_str(&format!("text-decoration:{};", lines.join(" ")));
    }
    if let Some(size) = properties
        .and_then(|p| child(p, "sz"))
        .and_then(value)
        .and_then(|v| v.parse::<f32>().ok())
    {
        style.push_str(&format!("font-size:{}pt;", size / 2.));
    }
    if let Some(color) = properties
        .and_then(|p| child(p, "color"))
        .and_then(value)
        .filter(|c| c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()))
    {
        style.push_str(&format!("color:#{color};"));
    }
    if let Some(mark) = properties
        .and_then(|p| child(p, "highlight"))
        .and_then(value)
    {
        let color = match mark {
            "yellow" => Some("#fff176"),
            "green" => Some("#b9f6ca"),
            "cyan" => Some("#b2ebf2"),
            "magenta" => Some("#f8bbd0"),
            "red" => Some("#ffcdd2"),
            "lightGray" => Some("#e0e0e0"),
            _ => None,
        };
        if let Some(color) = color {
            style.push_str(&format!("background:{color};"));
        }
    }
    let script = properties
        .and_then(|p| child(p, "vertAlign"))
        .and_then(value);

    let mut text = String::new();
    for item in elements(node) {
        match item.tag_name().name() {
            "t" => text.push_str(&escape(item.text().unwrap_or_default())),
            "tab" => text.push_str("&emsp;"),
            "br" if item.attribute((W, "type")) == Some("page") => {
                text.push_str("<hr class=\"page\">")
            }
            "br" | "cr" => text.push_str("<br>"),
            "drawing" | "pict" => {
                if let Some(image) = image(item, context) {
                    text.push_str(&image);
                }
            }
            _ => {}
        }
    }
    if text.is_empty() {
        return;
    }
    let (open, close) = match script {
        Some("superscript") => ("<sup>", "</sup>"),
        Some("subscript") => ("<sub>", "</sub>"),
        _ => ("", ""),
    };
    if style.is_empty() {
        out.push_str(&format!("{open}{text}{close}"));
    } else {
        out.push_str(&format!(
            "<span style=\"{style}\">{open}{text}{close}</span>"
        ));
    }
}

/// 본문에 놓인 그림을 data URI의 `<img>`로.
fn image(node: Node, context: &mut Context) -> Option<String> {
    let blip = node.descendants().find(|n| n.has_tag_name((A, "blip")))?;
    let id = blip.attribute((R, "embed"))?;
    let (target, external) = context.relations.get(id)?.clone();
    if external {
        return None;
    }
    let path = match target.strip_prefix('/') {
        Some(absolute) => absolute.to_string(),
        None => format!("word/{target}"),
    };
    let bytes = read_part(&mut context.archive, &path)?;
    let mime = match path.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        // EMF, WMF 같은 그림은 웹뷰가 그리지 못한다.
        _ => return None,
    };
    let width = node
        .descendants()
        .find(|n| n.has_tag_name((WP, "extent")))
        .and_then(|e| e.attribute("cx"))
        .and_then(|cx| cx.parse::<f64>().ok())
        .map(|emu| emu / 9525.);
    let size = width.map_or_else(String::new, |w| format!(" style=\"width:{w:.0}px\""));
    Some(format!(
        "<img src=\"data:{mime};base64,{}\"{size}>",
        STANDARD.encode(bytes)
    ))
}

fn table(node: Node, out: &mut String, context: &mut Context) {
    out.push_str("<table>\n");
    for row in elements(node).filter(|n| n.tag_name().name() == "tr") {
        out.push_str("<tr>");
        for cell in elements(row).filter(|n| n.tag_name().name() == "tc") {
            let properties = child(cell, "tcPr");
            let span = properties
                .and_then(|p| child(p, "gridSpan"))
                .and_then(value)
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|&s| s > 1);
            // 세로로 이어진 칸은 위 칸의 내용을 되풀이하지 않고 비운다.
            let continued = properties
                .and_then(|p| child(p, "vMerge"))
                .is_some_and(|m| value(m) != Some("restart"));
            let fill = properties
                .and_then(|p| child(p, "shd"))
                .and_then(|s| s.attribute((W, "fill")))
                .filter(|c| c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()));
            out.push_str("<td");
            if let Some(span) = span {
                out.push_str(&format!(" colspan=\"{span}\""));
            }
            if let Some(fill) = fill {
                out.push_str(&format!(" style=\"background:#{fill}\""));
            }
            out.push('>');
            if !continued {
                for inner in elements(cell) {
                    block(inner, out, context);
                }
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>\n");
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    /// 굵은 글, 가운데 정렬 제목, 표, 링크, 그림이 든 시험용 docx.
    pub fn sample() -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let document = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:a="{A}" xmlns:wp="{WP}"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr><w:r><w:t>제목 &amp; 시험</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/><w:sz w:val="28"/><w:color w:val="FF0000"/></w:rPr><w:t>굵은 글</w:t></w:r><w:r><w:t xml:space="preserve"> 보통</w:t></w:r><w:r><w:br/><w:t>&lt;둘째 줄&gt;</w:t></w:r></w:p>
<w:p><w:hyperlink r:id="rLink"><w:r><w:t>링크</w:t></w:r></w:hyperlink><w:hyperlink r:id="rBad"><w:r><w:t>파일</w:t></w:r></w:hyperlink></w:p>
<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>합친 칸</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>왼쪽</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>오른쪽</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:drawing><wp:inline><wp:extent cx="952500" cy="952500"/><a:graphic><a:graphicData><a:blip r:embed="rImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
<w:p/>
</w:body></w:document>"#
        );
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rLink" Type="hyperlink" Target="https://example.com/?a=1&amp;b=2" TargetMode="External"/>
<Relationship Id="rBad" Type="hyperlink" Target="file:///C:/secret.txt" TargetMode="External"/>
<Relationship Id="rImg" Type="image" Target="media/image1.png"/>
</Relationships>"#;
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            ("[Content_Types].xml", b"<Types/>".to_vec()),
            ("word/document.xml", document.into_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes().to_vec()),
            ("word/media/image1.png", png),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn converts_text_tables_links_and_images() {
        let html = to_html(&sample()).unwrap();
        assert!(
            html.contains("<h1 style=\"text-align:center\">제목 &amp; 시험</h1>"),
            "{html}"
        );
        assert!(html.contains(
            "<span style=\"font-weight:bold;font-size:14pt;color:#FF0000;\">굵은 글</span> 보통<br>&lt;둘째 줄&gt;"
        ));
        assert!(html.contains("<a href=\"https://example.com/?a=1&amp;b=2\">링크</a>"));
        // 파일을 여는 링크는 글만 남긴다.
        assert!(html.contains("파일") && !html.contains("file:///"));
        assert!(
            html.contains(
                "<td colspan=\"2\"><p>합친 칸</p>
</td>"
            ),
            "{html}"
        );
        assert!(html.contains("<img src=\"data:image/png;base64,") && html.contains("width:100px"));
        assert!(html.contains("<p>&nbsp;</p>"));
    }

    #[test]
    fn rejects_broken_files() {
        assert!(to_html(b"not a zip").is_err());
    }
}

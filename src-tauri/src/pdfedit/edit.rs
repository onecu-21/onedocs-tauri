//! 고른 쪽들로 새 PDF를 만든다: 삭제, 순서 변경, 회전, 합치기, 나누기.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::{
    annot::{self, Mark, Space},
    forms::{self, Values, Widget},
    glyphs::Fonts,
};

/// 결과 문서의 쪽 하나.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PageRef {
    /// 원본 파일 번호.
    pub source: usize,
    /// 원본 안의 쪽 번호 (0부터).
    pub page: usize,
    /// 원래 방향에서 시계 방향으로 돌린 횟수 (0..4).
    pub turn: u8,
}

/// 쪽 나무에서 물려받는 속성.
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
/// 물려받기를 따라 올라갈 최대 깊이.
const DEPTH_LIMIT: usize = 64;

fn message(error: lopdf::Error) -> String {
    format!("PDF를 처리하지 못했습니다: {error}")
}

fn load(bytes: &[u8]) -> Result<Document, String> {
    let document = Document::load_mem(bytes).map_err(message)?;
    if document.is_encrypted() || document.was_encrypted() {
        return Err("암호화된 PDF는 편집할 수 없습니다".into());
    }
    Ok(document)
}

/// 편집할 수 있는 파일이라면 쪽 수를 돌려준다.
pub fn page_count(bytes: &[u8]) -> Result<usize, String> {
    Ok(load(bytes)?.get_pages().len())
}

/// 편집할 수 있는 파일인지 확인한다. 쪽 수가 `pages`와 같아야 한다.
pub fn check(bytes: &[u8], pages: usize) -> Result<(), String> {
    if page_count(bytes)? != pages {
        return Err("쪽 구성을 정확히 읽지 못해 편집할 수 없습니다".into());
    }
    Ok(())
}

/// 파일을 고치지 않고 쪽의 좌표계를 구한다.
pub fn page_space(document: &Document, page: ObjectId) -> Option<Space> {
    // 물려받는 속성을 모으려면 사본이 필요하지 않도록, 부모를 따라 직접 찾는다.
    let inherited = |key: &[u8]| {
        let mut current = page;
        for _ in 0..DEPTH_LIMIT {
            let node = document.get_dictionary(current).ok()?;
            if let Ok(value) = node.get(key) {
                return Some(resolve(document, value));
            }
            current = node.get(b"Parent").and_then(Object::as_reference).ok()?;
        }
        None
    };
    let rectangle = |key: &[u8]| -> Option<[f32; 4]> {
        let values: Vec<f32> = inherited(key)?
            .as_array()
            .ok()?
            .iter()
            .filter_map(|v| resolve(document, v).as_float().ok())
            .collect();
        let [a, b, c, d] = values[..] else {
            return None;
        };
        Some([a.min(c), b.min(d), a.max(c), b.max(d)])
    };
    // 상자가 없는 쪽은 뷰어들처럼 레터 용지로 본다.
    let media = rectangle(b"MediaBox").unwrap_or([0., 0., 612., 792.]);
    let crop = rectangle(b"CropBox").map_or(media, |c| {
        [
            c[0].max(media[0]),
            c[1].max(media[1]),
            c[2].min(media[2]),
            c[3].min(media[3]),
        ]
    });
    let rotate = inherited(b"Rotate")
        .and_then(|r| r.as_i64().ok())
        .unwrap_or(0);
    Some(Space { crop, rotate })
}

/// 파일의 모든 입력 칸.
pub fn widgets(bytes: &[u8]) -> Result<Vec<Widget>, String> {
    let mut document = load(bytes)?;
    let ids: Vec<ObjectId> = document.get_pages().into_values().collect();
    let mut found = Vec::new();
    for (index, id) in ids.into_iter().enumerate() {
        flatten(&mut document, id)?;
        let space = space(&document, id)?;
        found.extend(forms::widgets(&document, index, id, space));
    }
    Ok(found)
}

fn resolve<'a>(document: &'a Document, object: &'a Object) -> &'a Object {
    document.dereference(object).map_or(object, |(_, o)| o)
}

fn dictionary<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    resolve(document, object).as_dict().ok()
}

/// 부모에게서 물려받던 속성을 쪽에 직접 넣는다.
fn flatten(document: &mut Document, page: ObjectId) -> Result<(), String> {
    for key in INHERITED {
        let mut current = page;
        let mut found = None;
        for _ in 0..DEPTH_LIMIT {
            let node = document.get_dictionary(current).map_err(message)?;
            if let Ok(value) = node.get(key) {
                found = Some(value.clone());
                break;
            }
            match node.get(b"Parent").and_then(Object::as_reference) {
                Ok(parent) => current = parent,
                Err(_) => break,
            }
        }
        if let Some(value) = found {
            document
                .get_dictionary_mut(page)
                .map_err(message)?
                .set(key.to_vec(), value);
        }
    }
    Ok(())
}

/// 지운 쪽의 입력 칸을 뺀 양식 필드. 남는 것이 없으면 `None`.
fn keep_field(
    document: &mut Document,
    field: ObjectId,
    removed: &HashSet<ObjectId>,
    depth: usize,
) -> Option<Object> {
    if removed.contains(&field) || depth > DEPTH_LIMIT {
        return None;
    }
    let node = document.get_dictionary(field).ok()?;
    let Some(kids) = node
        .get(b"Kids")
        .ok()
        .and_then(|kids| resolve(document, kids).as_array().ok())
        .cloned()
    else {
        return Some(Object::Reference(field));
    };
    let kept: Vec<Object> = kids
        .iter()
        .filter_map(|kid| kid.as_reference().ok())
        .filter_map(|kid| keep_field(document, kid, removed, depth + 1))
        .collect();
    if kept.is_empty() {
        return None;
    }
    document.get_dictionary_mut(field).ok()?.set("Kids", kept);
    Some(Object::Reference(field))
}

/// 쪽의 보기 좌표를 정하는 상자와 회전.
fn space(document: &Document, page: ObjectId) -> Result<Space, String> {
    page_space(document, page).ok_or_else(|| "쪽의 크기를 읽지 못했습니다".into())
}

/// 쪽의 주석 목록에 새 주석들을 더한다. `turn`은 이미 `/Rotate`에 더한 회전이다.
fn annotate(
    document: &mut Document,
    page: ObjectId,
    marks: &[&Mark],
    turn: u8,
    fonts: &mut Option<Fonts>,
) -> Result<(), String> {
    if marks.is_empty() {
        return Ok(());
    }
    let mut space = space(document, page)?;
    // 주석의 좌표는 돌리기 전의 방향을 기준으로 한다.
    space.rotate -= i64::from(turn) * 90;
    let mut list = document
        .get_dictionary(page)
        .map_err(message)?
        .get(b"Annots")
        .ok()
        .and_then(|a| resolve(document, a).as_array().ok())
        .cloned()
        .unwrap_or_default();
    for mark in marks {
        let id = annot::build(document, space, mark, fonts)?;
        document
            .get_dictionary_mut(id)
            .map_err(message)?
            .set("P", page);
        list.push(Object::Reference(id));
    }
    document
        .get_dictionary_mut(page)
        .map_err(message)?
        .set("Annots", list);
    Ok(())
}

pub fn assemble(
    sources: &[Arc<Vec<u8>>],
    pages: &[PageRef],
    marks: &[Mark],
    values: &[(usize, Values)],
) -> Result<Vec<u8>, String> {
    if pages.is_empty() {
        return Err("남은 쪽이 없습니다".into());
    }
    // 첫 원본은 문서 정보와 목차의 바탕이므로 쪽이 남지 않아도 읽는다.
    let mut used: Vec<usize> = pages.iter().map(|p| p.source).chain([0]).collect();
    used.sort_unstable();
    used.dedup();

    let mut output = Document::with_version("1.7");
    let mut next = 1;
    let mut chosen: BTreeMap<(usize, usize), ObjectId> = BTreeMap::new();
    // 지운 쪽과 그 주석. 다른 곳에서 가리켜도 내용이 남지 않게 비운다.
    let mut removed: HashSet<ObjectId> = HashSet::new();
    let mut base: Option<(Dictionary, Option<Object>)> = None;
    let mut forms: Vec<Dictionary> = Vec::new();
    let mut fonts = None;
    let mut filled = false;

    for source in used {
        let bytes = sources.get(source).ok_or("원본이 없습니다")?;
        let mut document = load(bytes)?;
        for (_, values) in values.iter().filter(|v| v.0 == source) {
            forms::fill(&mut document, values, &mut fonts)?;
            filled |= !values.is_empty();
        }
        document.renumber_objects_with(next);
        next = document.max_id + 1;
        let ids: Vec<ObjectId> = document.get_pages().into_values().collect();
        for (index, &id) in ids.iter().enumerate() {
            if pages.iter().any(|p| p.source == source && p.page == index) {
                flatten(&mut document, id)?;
                chosen.insert((source, index), id);
                continue;
            }
            removed.insert(id);
            if let Ok(page) = document.get_dictionary(id)
                && let Ok(annotations) = page.get(b"Annots")
                && let Ok(annotations) = resolve(&document, annotations).as_array()
            {
                removed.extend(annotations.iter().filter_map(|a| a.as_reference().ok()));
            }
        }
        let catalog = document.catalog().map_err(message)?.clone();
        if let Some(form) = catalog
            .get(b"AcroForm")
            .ok()
            .and_then(|form| dictionary(&document, form))
        {
            let mut form = form.clone();
            let fields = form
                .get(b"Fields")
                .ok()
                .and_then(|f| resolve(&document, f).as_array().ok())
                .cloned()
                .unwrap_or_default();
            form.set("Fields", fields);
            forms.push(form);
        }
        if source == 0 {
            base = Some((catalog, document.trailer.get(b"Info").ok().cloned()));
        }
        output.objects.extend(std::mem::take(&mut document.objects));
    }
    output.max_id = next - 1;
    for id in &removed {
        if let Some(object) = output.objects.get_mut(id) {
            *object = Object::Null;
        }
    }

    let (mut catalog, info) = base.ok_or("원본이 없습니다")?;
    let tree = output.new_object_id();
    let mut kids = Vec::with_capacity(pages.len());
    for reference in pages {
        let id = *chosen
            .get(&(reference.source, reference.page))
            .ok_or("없는 쪽입니다")?;
        let original = output
            .get_dictionary(id)
            .map_err(message)?
            .get(b"Rotate")
            .ok()
            .and_then(|r| resolve(&output, r).as_i64().ok())
            .unwrap_or(0);
        let rotate = (original + i64::from(reference.turn) * 90).rem_euclid(360);
        let page = output.get_dictionary_mut(id).map_err(message)?;
        page.set("Parent", tree);
        page.set("Rotate", rotate);
        kids.push(Object::Reference(id));
    }
    let count = kids.len() as i64;
    output.objects.insert(
        tree,
        Object::Dictionary(Dictionary::from_iter([
            ("Type", Object::Name(b"Pages".to_vec())),
            ("Count", Object::Integer(count)),
            ("Kids", Object::Array(kids)),
        ])),
    );
    catalog.set("Pages", tree);
    // 쪽 구성에 매인 정보와 서명 권한은 더는 맞지 않는다.
    for key in [
        b"StructTreeRoot".as_slice(),
        b"MarkInfo",
        b"PageLabels",
        b"Perms",
        b"AcroForm",
    ] {
        catalog.remove(key);
    }
    if !forms.is_empty() {
        let mut fields = Vec::new();
        for form in &forms {
            if let Ok(list) = form.get(b"Fields").and_then(Object::as_array) {
                let ids: Vec<ObjectId> =
                    list.iter().filter_map(|f| f.as_reference().ok()).collect();
                for id in ids {
                    fields.extend(keep_field(&mut output, id, &removed, 0));
                }
            }
        }
        let mut form = forms.swap_remove(0);
        form.remove(b"XFA");
        form.set("Fields", fields);
        // 채운 칸은 모양을 직접 만들었으므로 뷰어가 다시 만들지 않게 한다.
        if filled {
            form.set("NeedAppearances", false);
        }
        catalog.set("AcroForm", form);
    }
    for reference in pages {
        let key = (reference.source, reference.page);
        let own: Vec<&Mark> = marks.iter().filter(|m| (m.source, m.page) == key).collect();
        if let Some(&page) = chosen.get(&key) {
            annotate(&mut output, page, &own, reference.turn, &mut fonts)?;
        }
    }
    let root = output.add_object(catalog);
    output.trailer.set("Root", root);
    if let Some(info) = info {
        output.trailer.set("Info", info);
    }
    output.prune_objects();
    output.renumber_objects();

    let mut bytes = Vec::new();
    output
        .save_to(&mut bytes)
        .map_err(|error| format!("PDF를 만들지 못했습니다: {error}"))?;
    Ok(bytes)
}

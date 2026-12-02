//! OneDocs의 Android(그리고 데스크톱) 앱. 화면은 웹뷰(ui/)이고, 문서 읽기·쪽 그리기·저장은 Rust가 한다.
//! PDF·한글·docx를 보고, PDF에는 주석을 넣어 저장하며, docx는 새로 쓰거나 고쳐 저장한다.

mod document;
mod docx;
mod pdf;
mod pdfedit;
mod writer;

use std::sync::Mutex;

use document::{Document, Opened};
use tauri::{
    State,
    ipc::{InvokeBody, Request, Response},
};

/// 지금 연 문서. 한 창에 한 문서만 연다.
#[derive(Default)]
struct Current(Mutex<Option<Document>>);

/// 파일 내용을 그대로 받아 연다. 화면은 이름 대신 내용으로 종류를 알아낸다.
#[tauri::command]
async fn open_document(
    request: Request<'_>,
    current: State<'_, Current>,
) -> Result<Opened, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("파일 내용이 오지 않았습니다".into());
    };
    let (document, opened) = Document::open(bytes.clone())?;
    *current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")? = Some(document);
    Ok(opened)
}

/// 쪽 그림(PDF는 PNG, 한글 문서는 SVG)을 그대로 돌려준다.
#[tauri::command]
async fn render_page(
    index: usize,
    scale: f32,
    current: State<'_, Current>,
) -> Result<Response, String> {
    let current = current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")?;
    let document = current.as_ref().ok_or("연 문서가 없습니다")?;
    Ok(Response::new(document.render(index, scale.clamp(0.1, 8.))?))
}

/// 연 PDF에 화면에서 그린 주석을 넣은 새 PDF를 돌려준다.
#[tauri::command]
async fn save_pdf(
    marks: Vec<pdfedit::Input>,
    current: State<'_, Current>,
) -> Result<Response, String> {
    let current = current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")?;
    let Some(Document::Pdf(pdf)) = current.as_ref() else {
        return Err("PDF를 연 상태가 아닙니다".into());
    };
    let pages = pdf.sizes().len();
    let bytes = pdf.bytes.clone();
    // 저장은 시간이 걸릴 수 있어 잠금을 놓고 한다.
    drop(current);
    Ok(Response::new(pdfedit::save(&bytes, pages, &marks)?))
}

/// 편집 화면의 내용으로 docx 파일을 만든다.
#[tauri::command]
async fn save_docx(blocks: Vec<writer::Block>) -> Result<Response, String> {
    Ok(Response::new(writer::write(&blocks)?))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(Current::default())
        .invoke_handler(tauri::generate_handler![
            open_document,
            render_page,
            save_pdf,
            save_docx
        ])
        .run(tauri::generate_context!())
        .expect("앱을 시작하지 못했습니다");
}

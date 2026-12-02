//! OneDocs의 Android(그리고 데스크톱) 열람 앱. 화면은 웹뷰(ui/)이고, 문서 읽기와 쪽 그리기는 Rust가 한다.

mod document;
mod docx;
mod pdf;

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
async fn open_document(request: Request<'_>, current: State<'_, Current>) -> Result<Opened, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("파일 내용이 오지 않았습니다".into());
    };
    let (document, opened) = Document::open(bytes.clone())?;
    *current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")? = Some(document);
    Ok(opened)
}

/// 쪽 그림(PDF는 PNG, 한글 문서는 SVG)을 그대로 돌려준다.
#[tauri::command]
async fn render_page(index: usize, scale: f32, current: State<'_, Current>) -> Result<Response, String> {
    let current = current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")?;
    let document = current.as_ref().ok_or("연 문서가 없습니다")?;
    Ok(Response::new(document.render(index, scale.clamp(0.1, 8.))?))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(Current::default())
        .invoke_handler(tauri::generate_handler![open_document, render_page])
        .run(tauri::generate_context!())
        .expect("앱을 시작하지 못했습니다");
}

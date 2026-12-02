//! OneDocs의 Android(그리고 데스크톱) 앱. 화면은 웹뷰(ui/)이고, 문서 읽기·쪽 그리기·저장은 Rust가 한다.
//! PDF·한글·docx를 보고, PDF에는 주석을 넣어 저장하며, docx는 새로 쓰거나 고쳐 저장한다.
//!
//! 파일은 화면에서 고른 경로(Android는 `content://` 주소)만 받아 Rust가 직접 읽고 쓴다.
//! Android 웹뷰는 요청 본문을 넘기지 못해, 파일 내용을 화면과 주고받으면 JSON 숫자 배열이 된다.

mod document;
mod docx;
mod pdf;
mod pdfedit;
mod writer;

use std::{io::Write, str::FromStr, sync::Mutex};

use document::{Document, Opened};
use tauri::{AppHandle, Runtime, State, ipc::Response};
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

/// 지금 연 문서. 한 창에 한 문서만 연다.
#[derive(Default)]
struct Current(Mutex<Option<Document>>);

fn file_path(path: &str) -> FilePath {
    // 오류가 없는 변환이다 (URL이 아니면 일반 경로로 본다).
    FilePath::from_str(path).unwrap_or_else(|never| match never {})
}

/// 파일을 읽는다. 종류는 이름 대신 내용으로 알아낸다.
fn read<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<Vec<u8>, String> {
    app.fs()
        .read(file_path(path))
        .map_err(|e| format!("파일을 읽지 못했습니다: {e}"))
}

/// 파일에 쓴다. 있던 내용은 지운다.
fn write<R: Runtime>(app: &AppHandle<R>, path: &str, bytes: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    let mut file = app
        .fs()
        .open(file_path(path), options)
        .map_err(|e| format!("파일을 만들지 못했습니다: {e}"))?;
    file.write_all(bytes)
        .and_then(|()| file.flush())
        .map_err(|e| format!("파일에 쓰지 못했습니다: {e}"))
}

#[tauri::command]
async fn open_document<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    current: State<'_, Current>,
) -> Result<Opened, String> {
    let bytes = read(&app, &path)?;
    let (document, opened) = Document::open(bytes)?;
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

/// 연 PDF에 화면에서 그린 주석을 넣어 `path`에 저장한다.
#[tauri::command]
async fn save_pdf<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    marks: Vec<pdfedit::Input>,
    current: State<'_, Current>,
) -> Result<(), String> {
    let current = current.0.lock().map_err(|_| "문서 상태가 손상되었습니다")?;
    let Some(Document::Pdf(pdf)) = current.as_ref() else {
        return Err("PDF를 연 상태가 아닙니다".into());
    };
    let pages = pdf.sizes().len();
    let bytes = pdf.bytes.clone();
    // 저장은 시간이 걸릴 수 있어 잠금을 놓고 한다.
    drop(current);
    write(&app, &path, &pdfedit::save(&bytes, pages, &marks)?)
}

/// 편집 화면의 내용으로 docx 파일을 만들어 `path`에 저장한다.
#[tauri::command]
async fn save_docx<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    blocks: Vec<writer::Block>,
) -> Result<(), String> {
    write(&app, &path, &writer::write(&blocks)?)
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

# onedocs-tauri

[onedocs](https://github.com/onecu-21/onedocs)의 **Android** 앱입니다. PDF·한글(hwp, hwpx)·docx를 보고, PDF에 주석을 달아 저장하고, docx를 씁니다. 화면은 웹뷰(`ui/`), 문서 읽기와 쪽 그리기는 Rust(`src-tauri/`)가 하는 [Tauri 2](https://tauri.app) 앱입니다.

A document viewer for Android (PDF, HWP/HWPX, DOCX), built with Tauri 2. The interface is in Korean.

> ⚠️ 개발 초기 단계입니다. 중요한 문서는 사본으로 사용하세요.

## 기능

- **PDF 주석과 저장**: 펜(색 5가지, 굵기 3단계), 형광펜(영역), 글상자, 지우개, 되돌리기. 표준 PDF 주석으로 새 파일에 저장합니다(onedocs와 같은 코드).
- **docx 쓰기**: 새 문서를 만들거나 연 docx를 고쳐 저장합니다. 굵게·기울임·밑줄·취소선, 본문·제목, 정렬, 글자색, 되돌리기. 저장하면 화면에 보이는 내용(글, 표, 그림)으로 새 docx를 만들므로, 원본의 머리글·각주·스타일 같은 정보는 남지 않습니다.
- PDF: 쪽을 그림으로 보여 줍니다([hayro](https://github.com/LaurenzV/hayro)). 파일에 없는 한글 글꼴은 기기의 Noto Sans CJK로 대신합니다.
- 한글(hwp, hwpx): [rhwp](https://github.com/edwardkim/rhwp)로 읽고 쪽을 SVG로 그립니다.
- docx: 글(굵게, 기울임, 밑줄, 크기, 색), 정렬, 제목, 표, 그림, 링크를 HTML로 바꿔 보여 줍니다. Word와 쪽 나눔은 다릅니다.
- 파일 종류는 이름이 아니라 내용으로 알아냅니다(Android 파일 고르기는 이름에 확장자가 없을 때가 많음).
- 손가락: 끌어서 이동, 두 손가락으로 확대·축소. 주석은 S펜(스타일러스)으로 그리고, 펜이 없으면 "손가락 그리기"를 켠다
- 확대·축소 단추, 쪽 번호

## 아직 안 되는 것

- 한글 문서 고치기, 인쇄, PDF 글자 선택
- docx에 표·그림 새로 넣기, 글꼴·크기 바꾸기
- 다른 앱의 "연결 프로그램"으로 열기 (지금은 앱 안의 "열기"로 고름)
- 암호가 걸린 문서, 한컴 수식 글꼴이 없는 수식

## 내려받기

APK는 onedocs의 [Nightly 릴리스](https://github.com/onecu-21/onedocs/releases/tag/nightly)에 함께 올라갑니다(`onedocs-nightly-android.apk`). 설치할 때 "출처를 알 수 없는 앱" 허용이 필요합니다. arm64와 x86_64(에뮬레이터)를 지원합니다.

## 빌드

Node.js, Rust, Android SDK·NDK, JDK 17이 필요합니다.

```sh
npm ci
npx tauri android init
npx tauri icon ui/logo.svg
npx tauri android build --apk --target aarch64 --target x86_64   # 서명은 apksigner로 따로 한다
```

Rust 쪽 시험은 데스크톱에서 돌립니다.

```sh
cd src-tauri
cargo test
cargo clippy --all-targets -- -D warnings
```

`src-tauri/gen/`(Android 프로젝트)은 빌드할 때마다 `tauri android init`으로 만들며 저장소에 넣지 않습니다.

## 라이선스

[Apache License 2.0](LICENSE)

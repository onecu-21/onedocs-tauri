# onedocs-tauri

[onedocs](https://github.com/onecu-21/onedocs)의 **Android** 열람 앱입니다. 화면은 웹뷰(`ui/`), 문서 읽기와 쪽 그리기는 Rust(`src-tauri/`)가 하는 [Tauri 2](https://tauri.app) 앱입니다.

A document viewer for Android (PDF, HWP/HWPX, DOCX), built with Tauri 2. The interface is in Korean.

> ⚠️ 개발 초기 단계의 **열람 전용** 앱입니다. 문서를 고치거나 저장하지 않습니다.

## 기능

- PDF: 쪽을 그림으로 보여 줍니다([hayro](https://github.com/LaurenzV/hayro)). 파일에 없는 한글 글꼴은 기기의 Noto Sans CJK로 대신합니다.
- 한글(hwp, hwpx): [rhwp](https://github.com/edwardkim/rhwp)로 읽고 쪽을 SVG로 그립니다.
- docx: 글(굵게, 기울임, 밑줄, 크기, 색), 정렬, 제목, 표, 그림, 링크를 HTML로 바꿔 보여 줍니다. Word와 쪽 나눔은 다릅니다.
- 파일 종류는 이름이 아니라 내용으로 알아냅니다(Android 파일 고르기는 이름에 확장자가 없을 때가 많음).
- 두 손가락 확대, 확대·축소 단추, 쪽 번호

## 아직 안 되는 것

- 고치기와 저장, 인쇄, 글자 선택
- 다른 앱의 "연결 프로그램"으로 열기 (지금은 앱 안의 "열기"로 고름)
- 암호가 걸린 문서, 한컴 수식 글꼴이 없는 수식

## 내려받기

APK는 onedocs의 [Nightly 릴리스](https://github.com/onecu-21/onedocs/releases/tag/nightly)에 함께 올라갑니다(`onedocs-nightly-android.apk`). 디버그 서명이라 설치할 때 "출처를 알 수 없는 앱" 허용이 필요합니다. arm64와 x86_64(에뮬레이터)를 지원합니다.

## 빌드

Node.js, Rust, Android SDK·NDK, JDK 17이 필요합니다.

```sh
npm ci
npx tauri android init
npx tauri icon ui/logo.svg
npx tauri android build --apk --debug --target aarch64 --target x86_64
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

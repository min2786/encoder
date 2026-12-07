# SID Encoder

회사 작업에 맞춘 윈도우용 영상 인코더입니다.

**[설치 파일 내려받기](https://github.com/min2786/encoder/releases/latest/download/SID-Encoder-Setup.exe)**

| 프리셋 | 결과 |
|---|---|
| 카톡 화질 우선 | MP4 H.264, 파일당 290MB 안에서 최고 화질 |
| 카톡 속도 우선 | MP4 H.264, 최대 1080p, 원본과 화질을 비교해 기준(VMAF 85점)에 못 미치면 다시 인코딩 |
| 메일 | MP4 H.264, 네이버 대용량 첨부(2GB) 이하 |
| 해외 전송용 | MP4 H.265, 최대 1080p |
| 표준 | MP4 H.264, 원본 해상도 |
| 납품용 | MOV 무손실. 가능하면 원본을 다시 압축하지 않고 그대로 담음 |

- 결과는 `원본파일_변환.mp4`로 저장하고, 원본과 기존 파일은 덮어쓰지 않습니다.
- 소리가 없거나 무음이면 소리를 뺍니다.
- 소리는 포함·제외하거나 다른 소리 파일을 넣을 수 있고, SID 로고나 이미지를 워터마크로 넣을 수 있습니다.
- 번호가 이어지는 PNG·JPG·TIF 묶음도 변환합니다. 빠진 프레임이 있으면 알려 줍니다.

## 배포

`main`에 올리면 GitHub Actions가 테스트 → 설치 파일 제작 → 윈도우에 설치해 점검 → 릴리스까지 자동으로 합니다.
설치된 프로그램은 새 버전을 알려 주고, 사용자가 누를 때 설치합니다.

## 개발

Tauri 2(Rust) + FFmpeg. `core`는 인코딩 엔진, `src-tauri`는 프로그램, `ui`는 화면입니다.

```
npm ci
npm run ffmpeg                    # 윈도우용 FFmpeg 받기
npx tauri dev
cargo test -p sid-encoder-core
```

FFmpeg는 GPL 라이선스로 함께 배포됩니다. 자세한 내용은 설치 폴더의 `ffmpeg`에 있습니다.

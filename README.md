# Scano

Cross-platform in-place screenshot translation, text translation, OCR, and screen-pinning desktop application written in Rust (Windows 11 & Linux Wayland).

跨平台原位截图翻译、文本翻译、OCR 取字与贴图钉屏桌面工具（基于 Rust，原生支持 Windows 11 与 Linux Wayland）。

## Features

- **In-place Screenshot Translation**: Capture any region, run OCR and translation, and render translated text seamlessly in place.
- **Text Translation & Dictionary**: Clean 1+1 dual-pane workspace supporting 18+ mainstream languages, keyless built-in engines (Volcengine, Bing Edge, Google, Youdao, Transmart) plus custom LLM / DeepL / cloud engines, integrated Cambridge / Youdao / offline ECDICT (`stardict.db`) dictionary, and direct Microsoft Edge Read Aloud neural TTS.
- **Screenshot OCR**: Extract and edit text directly from screen captures with automatic clipboard copy.
- **Screen Pinning**: Float translated screenshots always-on-top with zoom, compare-original toggle, and quick export.

## Download

Pre-built Windows (`scano-windows-x64.zip`) and Linux (`scano-linux-x64`) binaries are built automatically from this repository via GitHub Actions and published on the [GitHub Releases](https://github.com/zephyr011111/scano/releases) page.

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Build Transparency**: All release artifacts are built exclusively by automated [GitHub Actions](.github/workflows/release.yml) workflows from public commits in this repository.
- **Privacy**: Scano does not collect telemetry or user analytics. Network requests are sent only to the translation, dictionary, OCR, or TTS endpoints explicitly invoked by the user.

## License

This project is licensed under the [MIT License](LICENSE).

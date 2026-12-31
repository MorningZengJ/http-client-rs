httpc 0.7.1

- 桌面端发布现已覆盖 macOS（Apple Silicon 与 Intel DMG）、Linux x64（AppImage 与 deb）和 Windows x64（NSIS），各平台原生构建；四个构建均支持签名自动更新，首个多平台版本需要手动安装一次
- macOS 构建为 ad-hoc 签名、未公证，首次打开需在“系统设置 → 隐私与安全性”中允许
- Linux 构建提供 AppImage（可能需要 FUSE / `libfuse2`）以及面向提供 WebKitGTK 4.1 的 Debian/Ubuntu 的 Debian 包
- GitHub Actions 现在会在 Windows、Linux 和 macOS 上对推送与 Pull Request 运行 Rust 与前端检查、版本一致性校验和发布资产测试
- 推送 `v<major>.<minor>.<patch>` 格式的 tag 会在四个平台原生构建并上传到草稿 GitHub Release，随后生成包含四个平台与多语言发布说明的 `latest.json` 并发布 Release
- `scripts/release.mjs` 现在会收集当前平台的安装包与签名（Windows NSIS、macOS 应用归档、Linux AppImage 与 deb）；本地构建仍只构建当前平台

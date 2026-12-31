httpc 0.7.1

- Desktop releases now cover macOS (Apple Silicon and Intel DMG), Linux x64 (AppImage and deb) and Windows x64 (NSIS), built natively on each platform; signed in-app updates work on all four builds, and the first multi-platform release must be installed manually once
- macOS builds are ad-hoc signed and not notarized, so the first launch must be allowed in System Settings → Privacy & Security
- Linux builds offer an AppImage (may need FUSE / `libfuse2`) and a Debian package for Debian/Ubuntu with WebKitGTK 4.1
- GitHub Actions now runs the Rust and frontend checks, version consistency and release asset tests on Windows, Linux and macOS for pushes and pull requests
- Pushing a `v<major>.<minor>.<patch>` tag builds all four platforms natively into a draft GitHub Release, then generates a `latest.json` with all four platforms and the localized release notes and publishes the Release
- `scripts/release.mjs` now collects the current platform's bundles and signatures (Windows NSIS, macOS app archive, Linux AppImage and deb); local builds remain single-platform

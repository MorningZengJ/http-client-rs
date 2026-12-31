httpc 0.6.0

- Ctrl+点击变量现在只按当前选中的环境解析环境文件；未选择环境或该环境未定义此名称时，编辑器会打开环境选择器；`.http` 标签页与请求头规则文件行为一致
- 窗口重新获得焦点或切换活动标签页时会同步外部文件改动，并新增文件变更事件与静默磁盘重载的调试计数
- 编辑器就绪时以及 Monaco 换成复用模型后会同步 store 内容，缓冲区不再与 store 脱节
- 实际执行请求时会显示 Exchange 窗口，并展开被折叠的 Response 区域
- CI 与发布自动化：GitHub Actions 在推送与 pull request 时于 Windows 上运行 Rust 与前端检查及版本一致性校验；推送 `v<major>.<minor>.<patch>` tag 会重新执行检查、构建 NSIS 安装包并连同 `latest.json` 发布 GitHub Release；`scripts/release.mjs` 新增 `--notes-from-tag`，`--publish` 现在会推送版本提交与 tag

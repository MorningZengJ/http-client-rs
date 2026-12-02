httpc 0.2.0

- httpc 首次发布：IDEA 风格的 .http 客户端，支持 .http 解析、{{}} 变量与动态变量、按环境隔离的变量、--var 覆盖与 httpc run --all
- 请求编写：> name = 从响应提取变量并链式传入后续请求，< ./file 文件体引用、x-www-form-urlencoded 表单与 >> / >>! 响应保存
- 基于 Tauri 2 + React + Monaco 的桌面 GUI：请求列表、编辑器、响应面板、环境选择、网络控制台风格，多套皮肤、可拖拽分栏，以及代理设置（直连、系统、手动，含 SOCKS5 与连接探测，遵循系统代理绕过）
- 工作区文件夹树：多根挂载、行内运行按钮、多选、回收站删除与撤销重做，以及失效挂载徽标与一键卸载
- IDEA 风格六区工具窗口停靠：拖拽重停靠、Alt 快捷键，布局与分栏尺寸持久化
- 由 QuickJS 驱动的目录拦截器：.js/.ts 钩子（order/onRequest/onResponse）、Deno 风格导入、runRequest/resendRequest 全局函数与格式化的 console 日志
- Exchange 窗口整合请求、响应、历史与日志，支持跳转、重跑、复制为 cURL，以及自动保存并默认折叠的 <> 响应引用
- 从 cURL、Postman、OpenAPI 与 HAR 导入请求，支持预览、追加或新建文件，并可选择将 Postman 变量合并进环境文件
- 编辑器：诊断与上下文感知补全、可配置的 Alt+/ 补全快捷键、按选区或整文件跨 JSON、JS、TS、HTML、CSS、XML、Markdown 与 .http 格式化、按文件持久化的光标与滚动位置，以及 Ctrl+点击跳转
- 英文与简体中文界面，支持系统语言检测与语言设置，README 双语
- 错误与警告横幅队列、可展开的通知面板、文件监听实时刷新，以及外部改动冲突合并
- 通过 GitHub Releases 自动更新：自动检查、后台下载、更新横幅与状态栏入口，发布说明按 Markdown 渲染并随界面语言本地化
- 单次运行内共享 Cookie（IDEA 语义）：同一轮请求共享 Cookie，`@no-cookie-jar` 让该请求既不读取也不写入 Cookie，`@no-auto-encoding` 按原文发送表单体

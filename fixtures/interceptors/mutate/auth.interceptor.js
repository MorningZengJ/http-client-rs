// 演示：注入请求头 + 改写响应头（同目录 demo.http 的每次执行都会经过本文件）。
export function order() { return 10; }

export function onRequest(request) {
  request.headers["X-Intercepted"] = "demo-" + request.method;
}

export function onResponse(response, request) {
  response.headers["X-Hook-Seen"] = request.url;
}

// 未登录自动重试示例（改为 async 钩子后取消注释，按需调整登录文件/检测条件）：
// let token = null;
// export async function onRequest(request) {
//   if (token) request.headers.Authorization = "Bearer " + token;
// }
// export async function onResponse(response, request) {
//   if (response.status === 401 && response.body.includes("未登录") && !request.headers.Authorization) {
//     const login = await runRequest("auth.http", "login");
//     token = JSON.parse(login.body).token;
//     request.headers.Authorization = "Bearer " + token;
//     return await resendRequest(request); // 重试响应即最终响应，不会再次进入 onResponse
//   }
// }

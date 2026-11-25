// 演示：注入请求头 + 改写响应头（同目录 demo.http 的每次执行都会经过本文件）。
export function order() { return 10; }

export function onRequest(request) {
  request.headers["X-Intercepted"] = "demo-" + request.method;
}

export function onResponse(response, request) {
  response.headers["X-Hook-Seen"] = request.url;
}

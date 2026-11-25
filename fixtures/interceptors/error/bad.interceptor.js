// 演示：钩子抛错 → 本次请求被阻断，错误含文件名与堆栈。
export function onRequest(request) {
  throw new Error("拦截演示：故意抛错");
}

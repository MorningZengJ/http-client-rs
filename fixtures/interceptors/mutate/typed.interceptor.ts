// 演示：.ts 拦截器 + 相对导入本地 TS（类型在加载时被剥离）。
import { tag } from "./helper.ts";

export function order(): number {
  return 20;
}

interface Marker {
  header: string;
}

export function onRequest(request: { headers: Record<string, string> }): void {
  const marker: Marker = { header: tag("ts") };
  request.headers["X-Typed"] = marker.header;
}

/** Decode a raw response body (`number[]`) as UTF-8 text. */
export function decodeBody(body: number[]): string {
  return new TextDecoder().decode(new Uint8Array(body));
}

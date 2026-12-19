/** Unicode scalar positions as in string iteration, including one for a lone
 * UTF-16 surrogate. Avoid materializing every character of a large document. */
export function characterCount(text: string): number {
  let length = text.length;
  const pairs = /[\uD800-\uDBFF][\uDC00-\uDFFF]/g;
  while (pairs.test(text)) length--;
  return length;
}

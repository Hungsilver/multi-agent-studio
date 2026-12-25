/** `src/a.ts`, `a.ts:12`, `C:\w\a.ts:3-9`: có thư mục hoặc số dòng, để không nhầm với `Math.min`. */
export function isFileReference(text: string): boolean {
  return /[\\/]|:\d/.test(text) && /^(?:[a-z]:)?[\\/]?[\w@.()[\]-]+(?:[\\/][\w@.()[\]-]+)*\.[a-z]\w{0,9}(?::\d+(?:[:-]\d+)?)?$/i.test(text)
}

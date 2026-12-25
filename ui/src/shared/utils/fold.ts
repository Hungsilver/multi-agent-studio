/** Lowercase and drop Vietnamese diacritics for search. NFC input keeps one char per char, like `fold` in the core. */
export function fold(s: string): string {
  return Array.from(s, (c) => c.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '').replace('đ', 'd') || c).join('')
}

/** True when every word of `query` appears somewhere in `text`. */
export function matchesWords(text: string, query: string): boolean {
  const folded = fold(text)
  return fold(query).split(/\s+/).every((w) => folded.includes(w))
}

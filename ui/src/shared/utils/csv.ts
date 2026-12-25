/** RFC 4180 CSV with a BOM so Excel reads Vietnamese correctly. NULL becomes an empty field, '' becomes "". */
export function toCsv(columns: string[], rows: (string | null)[][]): string {
  const cell = (v: string | null): string => (v === null ? '' : v === '' || /[",\r\n]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v)
  return `\uFEFF${[columns, ...rows].map((r) => r.map(cell).join(',')).join('\r\n')}\r\n`
}

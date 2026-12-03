/** Monaco language id for a file path (no Monaco import, safe for any bundle). */
export function detectMonacoLanguage(filePath: string): string {
  const lower = filePath.toLowerCase()
  if (lower.endsWith('.ts') || lower.endsWith('.tsx')) return 'typescript'
  if (lower.endsWith('.js') || lower.endsWith('.jsx') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) return 'javascript'
  if (lower.endsWith('.json')) return 'json'
  if (lower.endsWith('.css') || lower.endsWith('.scss')) return 'css'
  if (lower.endsWith('.html')) return 'html'
  if (lower.endsWith('.md')) return 'markdown'
  if (lower.endsWith('.cs')) return 'csharp'
  if (lower.endsWith('.ps1')) return 'powershell'
  if (lower.endsWith('.py')) return 'python'
  if (lower.endsWith('.sql')) return 'sql'
  if (lower.endsWith('.yml') || lower.endsWith('.yaml')) return 'yaml'
  if (lower.endsWith('.xml') || lower.endsWith('.csproj')) return 'xml'
  if (lower.endsWith('.sh')) return 'shell'
  return 'plaintext'
}

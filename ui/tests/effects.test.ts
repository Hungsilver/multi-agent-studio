import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, it } from 'vitest'

// Chrome 159 trả về Promise từ scrollIntoView: effect trả lại nó thì React coi là hàm dọn dẹp và sập cả app.
it('no effect returns the result of scrollIntoView', () => {
  const root = join(__dirname, '../src/renderer')
  const bad = readdirSync(root, { recursive: true, encoding: 'utf8' })
    .filter((f) => /\.tsx?$/.test(f))
    .filter((f) => /use(Layout)?Effect\(\(\) => [^{\n]*scroll\w*\(/.test(readFileSync(join(root, f), 'utf8')))
  expect(bad).toEqual([])
})

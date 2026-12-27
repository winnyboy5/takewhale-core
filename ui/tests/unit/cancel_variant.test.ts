// #226: stopping a running transfer or step loses no data, so its button is
// not red. Red (danger) stays for actions that throw work away.
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'

const root = join(__dirname, '../../src')
function vueFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n)
    return statSync(p).isDirectory() ? vueFiles(p) : p.endsWith('.vue') ? [p] : []
  })
}

describe('#226 Cancel on a running operation is not a danger button', () => {
  it('no Button that calls ops.cancel uses variant="danger"', () => {
    const hits: string[] = []
    let cancels = 0
    for (const f of vueFiles(root)) {
      for (const m of readFileSync(f, 'utf8').matchAll(/<Button\b[^>]*@click="ops\.cancel\([^"]*"[^>]*>/g)) {
        cancels++
        if (/variant="danger"/.test(m[0])) hits.push(`${relative(root, f)}: ${m[0]}`)
      }
    }
    expect(cancels).toBeGreaterThanOrEqual(5)
    expect(hits).toEqual([])
  })
})

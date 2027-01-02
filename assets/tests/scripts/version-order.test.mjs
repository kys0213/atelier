import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { EQUAL_PAIRS, INVALID_VERSIONS, ORDERED_PAIRS } from './version-pairs.mjs'

const file = path => fileURLToPath(new URL(path, import.meta.url))
const LIBRARY = file('../../scripts/version-order.sh')
const INSTALL_SH = file('../../../install.sh')
const TABLE = readFileSync(file('../../../tests/fixtures/semver-order.tsv'), 'utf8')
  .trimEnd()
  .split('\n')
  .map(line => line.split('\t'))
const SHELLS = ['/bin/sh', '/bin/dash', '/bin/bash'].filter(shell => existsSync(shell))

function versionOrderSource(path) {
  const found = readFileSync(path, 'utf8').match(/^version_order\(\) \{\n[\s\S]*?\n\}\n/m)
  assert.ok(found, `no version_order in ${path}`)
  return found[0]
}

function answers(shell, definitions, name, pairs) {
  const calls = pairs.map(([left, right]) => `${name} '${left}' '${right}'`).join('\n')
  const run = spawnSync(shell, ['-eu', '-c', `${definitions}\n${calls}`], {
    encoding: 'utf8',
    env: { PATH: '/usr/bin:/bin', LC_ALL: 'en_US.UTF-8' },
  })
  // bash 는 시스템에 없는 로캘을 받으면 stderr 에 경고를 쓰고 그대로 실행한다.
  assert.equal(run.stderr.replace(/^.*warning: setlocale: .*\n/gm, ''), '')
  assert.equal(run.status, 0)
  return run.stdout.trimEnd().split('\n')
}

const cases = []
for (const [lower, higher] of [...TABLE, ...ORDERED_PAIRS]) {
  cases.push([lower, higher, '-1'], [higher, lower, '1'], [lower, lower, '0'], [higher, higher, '0'])
}
for (const [left, right] of EQUAL_PAIRS) cases.push([left, right, '0'], [right, left, '0'])
for (const bad of [...INVALID_VERSIONS, '']) cases.push([bad, '1.0.0', 'invalid'], ['1.0.0', bad, 'invalid'])

const labelled = (list, results) => list.map(([left, right], i) => `${left} ${right} ${results[i]}`)
const expected = list => labelled(list, list.map(([, , order]) => order))

describe('version-order.sh and install.sh', () => {
  test('define the same version_order', () => {
    assert.equal(versionOrderSource(LIBRARY), versionOrderSource(INSTALL_SH))
  })

  for (const shell of SHELLS) {
    test(`version-order.sh follows SemVer precedence in ${shell}`, () => {
      const results = answers(shell, `. '${LIBRARY}'`, 'compare_versions', cases)

      assert.deepEqual(labelled(cases, results), expected(cases))
    })

    test(`install.sh follows the same precedence in ${shell}`, () => {
      const bare = cases.filter(([left, right]) => !/^v\d/.test(left) && !/^v\d/.test(right))

      const results = answers(shell, versionOrderSource(INSTALL_SH), 'version_order', bare)

      assert.deepEqual(labelled(bare, results), expected(bare))
    })
  }
})

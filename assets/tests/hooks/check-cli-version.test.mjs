import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const PLUGIN_SRC = fileURLToPath(new URL('../..', import.meta.url))
const SYSTEM_PATH = '/usr/bin:/bin'

let root
let home
let installDir
let plugin

beforeEach(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), 'check-cli-version-')))
  home = join(root, 'home')
  installDir = join(home, '.local/bin')
  plugin = join(root, 'plugin')
  for (const file of ['hooks/check-cli-version.sh', 'scripts/absolute-path.sh']) {
    mkdirSync(dirname(join(plugin, file)), { recursive: true })
    copyFileSync(join(PLUGIN_SRC, file), join(plugin, file))
  }
  mkdirSync(join(plugin, '.claude-plugin'))
  writeFileSync(join(plugin, '.claude-plugin/plugin.json'), '{"version": "0.68.1"}')
  mkdirSync(installDir, { recursive: true })
})

afterEach(() => rmSync(root, { recursive: true, force: true }))

function install(version) {
  const file = join(installDir, 'atelier')
  writeFileSync(file, `#!/bin/sh\necho "atelier ${version}"\n`)
  chmodSync(file, 0o755)
}

function checkVersion(path) {
  const run = spawnSync(join(plugin, 'hooks/check-cli-version.sh'), [], {
    cwd: root,
    encoding: 'utf8',
    env: { HOME: home, PATH: path },
    input: '{}',
  })
  return { code: run.status, stdout: run.stdout, stderr: run.stderr }
}

describe('check-cli-version.sh of an older plugin', () => {
  for (const version of ['1.0.0', '1.0.0-rc.1']) {
    for (const [place, path] of [
      ['on', () => `${installDir}:${SYSTEM_PATH}`],
      ['missing from', () => SYSTEM_PATH],
    ]) {
      test(`does not report ${version} as old with the install directory ${place} PATH`, () => {
        install(version)

        assert.deepEqual(checkVersion(path()), { code: 0, stdout: '', stderr: '' })
      })
    }
  }

  test('reports a lower CLI on PATH', () => {
    install('0.68.0')

    const run = checkVersion(`${installDir}:${SYSTEM_PATH}`)

    assert.equal(run.code, 0, run.stderr)
    assert.match(run.stdout, /업데이트 필요: v0\.68\.0 → v0\.68\.1/)
  })
})

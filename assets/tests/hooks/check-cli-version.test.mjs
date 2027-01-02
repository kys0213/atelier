import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, test } from 'node:test'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { EQUAL_PAIRS, INVALID_VERSIONS, ORDERED_PAIRS } from '../scripts/version-pairs.mjs'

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
  for (const dir of ['hooks', 'scripts']) cpSync(join(PLUGIN_SRC, dir), join(plugin, dir), { recursive: true })
  mkdirSync(join(plugin, '.claude-plugin'))
  pluginIs('0.68.1')
  mkdirSync(installDir, { recursive: true })
})

afterEach(() => rmSync(root, { recursive: true, force: true }))

function pluginIs(version) {
  writeFileSync(join(plugin, '.claude-plugin/plugin.json'), JSON.stringify({ version }))
}

function installScript(body) {
  const file = join(installDir, 'atelier')
  writeFileSync(file, `#!/bin/sh\n${body}\n`)
  chmodSync(file, 0o755)
}

function install(version) {
  installScript(`echo "atelier ${version}"`)
}

function checkVersion(path, timeout) {
  const run = spawnSync(join(plugin, 'hooks/check-cli-version.sh'), [], {
    cwd: root,
    timeout,
    encoding: 'utf8',
    env: { HOME: home, PATH: path },
    input: '{}',
  })
  const endedBeforeInput = run.error?.code === 'EPIPE' && run.status !== null
  const code = run.error && !endedBeforeInput ? run.error.code : run.status
  return { code, stdout: run.stdout, stderr: run.stderr }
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

const SILENT = { code: 0, stdout: '', stderr: '' }

describe('check-cli-version.sh ordering versions', () => {
  const check = () => checkVersion(`${installDir}:${SYSTEM_PATH}`)

  for (const [lower, higher] of ORDERED_PAIRS) {
    test(`reports ${lower} as older than ${higher}`, () => {
      pluginIs(higher)
      install(lower)

      assert.deepEqual(check(), {
        code: 0,
        stdout: `atelier CLI 업데이트 필요: v${lower} → v${higher}. /atelier:update 를 실행하세요.\n`,
        stderr: '',
      })
    })

    test(`does not report ${higher} as older than ${lower}`, () => {
      pluginIs(lower)
      install(higher)

      assert.deepEqual(check(), SILENT)
    })
  }

  for (const [left, right] of EQUAL_PAIRS) {
    for (const [cli, version] of [[left, right], [right, left]]) {
      test(`stays silent for CLI ${cli} and plugin ${version}`, () => {
        pluginIs(version)
        install(cli)

        assert.deepEqual(check(), SILENT)
      })
    }
  }

  for (const bad of INVALID_VERSIONS) {
    for (const [cli, version] of [[bad, '1.0.0'], ['1.0.0', bad]]) {
      test(`stays silent for CLI "${cli}" and plugin "${version}"`, () => {
        pluginIs(version)
        install(cli)

        assert.deepEqual(check(), SILENT)
      })
    }
  }
})

describe('check-cli-version.sh when it cannot compare', () => {
  beforeEach(() => install('0.0.1'))

  for (const [state, breakLibrary, stderr] of [
    ['missing', file => rmSync(file, { force: true }), /version-order\.sh/],
    ['cut short', file => writeFileSync(file, 'compare_versions() {\n'), /version-order\.sh/],
    ['empty', file => writeFileSync(file, ''), /compare_versions/],
  ]) {
    test(`does not block or report when version-order.sh is ${state}`, () => {
      breakLibrary(join(plugin, 'scripts/version-order.sh'))

      const run = checkVersion(`${installDir}:${SYSTEM_PATH}`)

      assert.equal(run.code, 0, run.stderr)
      assert.equal(run.stdout, '')
      assert.match(run.stderr, stderr)
    })
  }

  test('does not block or report without awk', () => {
    const tools = join(root, 'tools')
    mkdirSync(tools)
    for (const [name, target] of [
      ['bash', '/bin/bash'],
      ['cat', '/bin/cat'],
      ['dirname', '/usr/bin/dirname'],
      ['grep', '/usr/bin/grep'],
      ['head', '/usr/bin/head'],
      ['sed', '/usr/bin/sed'],
    ]) {
      symlinkSync(target, join(tools, name))
    }

    const run = checkVersion(`${installDir}:${tools}`)

    assert.equal(run.code, 0, run.stderr)
    assert.equal(run.stdout, '')
  })
})

const UPDATE = 'atelier CLI 업데이트 필요: v0.0.1 → v0.68.1. /atelier:update 를 실행하세요.\n'

describe('check-cli-version.sh with a CLI that does not behave', () => {
  const check = timeout => checkVersion(`${installDir}:${SYSTEM_PATH}`, timeout)

  for (const [behavior, body, expected] of [
    ['prints no newline', 'printf "atelier 0.0.1"', { code: 0, stdout: UPDATE, stderr: '' }],
    ['prints nothing', ':', SILENT],
    ['fails without output', 'exit 1', SILENT],
    ['fails after its version', 'echo "atelier 0.0.1"; exit 1', { code: 0, stdout: UPDATE, stderr: '' }],
    ['cannot be executed by the kernel', 'exec /nonexistent/atelier', SILENT],
  ]) {
    test(`handles a CLI that ${behavior}`, () => {
      installScript(body)

      assert.deepEqual(check(), expected)
    })
  }
})

describe('check-cli-version.sh with a CLI that leaves processes behind', () => {
  const pidFile = () => join(root, 'pids')
  const record = pid => `echo ${pid} >> '${pidFile()}'`
  const recordedPids = () => (existsSync(pidFile()) ? readFileSync(pidFile(), 'utf8').split('\n').filter(Boolean).map(Number) : [])

  function isAlive(pid) {
    try {
      process.kill(pid, 0)
      return true
    } catch (error) {
      if (error.code === 'ESRCH') return false
      throw error
    }
  }

  afterEach(() => {
    for (const pid of recordedPids()) if (pid > 1 && isAlive(pid)) process.kill(pid, 'SIGKILL')
  })

  async function assertAllEnded(processes) {
    const pids = recordedPids()
    assert.equal(pids.length, processes, 'the fake CLI ran')
    for (let tries = 0; tries < 50 && pids.some(isAlive); tries += 1) await sleep(20)
    assert.deepEqual(pids.filter(isAlive), [])
  }

  const hang = output => [record('$$'), output, 'exec /bin/sleep 25'].join('\n')
  const child = () => `/bin/sleep 25 &\n${record('$!')}`

  for (const [behavior, body, processes, stdout] of [
    ['hangs before its version', () => hang(''), 1, ''],
    ['hangs in the middle of the version line', () => hang('printf "atelier 0.0.1"'), 1, ''],
    ['hangs after its version', () => hang('echo "atelier 0.0.1"'), 1, UPDATE],
    ['ignores TERM', () => `trap '' TERM\n${hang('')}`, 1, ''],
    ['waits for a child it started', () => [record('$$'), child(), 'wait'].join('\n'), 2, ''],
    ['leaves a child after its version', () => [record('$$'), child(), 'echo "atelier 0.0.1"'].join('\n'), 2, UPDATE],
  ]) {
    test(`ends in time and leaves no process of a CLI that ${behavior}`, async () => {
      installScript(body())

      const run = checkVersion(`${installDir}:${SYSTEM_PATH}`, 20000)

      assert.deepEqual(run, { code: 0, stdout, stderr: '' })
      await assertAllEnded(processes)
    })
  }

  test('leaves no process when the hook is told to stop', { timeout: 20000 }, async () => {
    installScript([record('$$'), child(), 'wait'].join('\n'))
    const hook = spawn(join(plugin, 'hooks/check-cli-version.sh'), [], {
      cwd: root,
      env: { HOME: home, PATH: `${installDir}:${SYSTEM_PATH}` },
      stdio: ['ignore', 'ignore', 'ignore'],
    })
    const ended = once(hook, 'exit')
    for (let tries = 0; tries < 300 && recordedPids().length < 2; tries += 1) await sleep(20)

    hook.kill('SIGTERM')

    assert.deepEqual(await ended, [0, null])
    await assertAllEnded(2)
  })
})

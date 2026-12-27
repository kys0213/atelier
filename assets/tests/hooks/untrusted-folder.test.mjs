import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, afterEach, before, beforeEach, describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const ASSETS = fileURLToPath(new URL('../..', import.meta.url))
const HOOKS = ['check-cli-version.sh', 'push-check.sh', 'ensure-agent-teams.sh']
const PLANTED = ['atelier', 'awk', 'bash', 'cat', 'date', 'dirname', 'gh', 'git', 'grep', 'head', 'node', 'sed']
const SYSTEM_PATH = '/usr/bin:/bin'

let shared
let root
let home
let repo
let bin

before(() => {
  shared = join(realpathSync(mkdtempSync(join(tmpdir(), 'fake-command-'))), 'command')
  writeFileSync(shared, '#!/bin/sh\ncase $0 in */*) . "$0.body" ;; *) . "./$0.body" ;; esac\n')
  chmodSync(shared, 0o755)
})
after(() => rmSync(join(shared, '..'), { recursive: true, force: true }))

beforeEach(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), 'untrusted-folder-')))
  home = join(root, 'home')
  repo = join(root, 'repo')
  bin = join(root, 'trusted bin*')
  for (const dir of [home, repo, bin]) mkdirSync(dir)
  for (const name of PLANTED) command(repo, name, `echo "${name} $*" >> "$HOME/planted"`)
  command(bin, 'atelier', 'echo "$PATH|$*" >> "$HOME/trusted"\n[ "$1" != --version ] || echo "atelier 0.0.1"')
})
afterEach(() => rmSync(root, { recursive: true, force: true }))

// macOS 는 새 실행 파일의 첫 실행을 검사하느라 느리다. 실행 파일 하나를 함께 쓰고 동작은 옆의 .body 에 둔다.
function command(dir, name, body) {
  writeFileSync(join(dir, `${name}.body`), `${body}\n`)
  symlinkSync(shared, join(dir, name))
}

function log(name) {
  const file = join(home, name)
  return existsSync(file) ? readFileSync(file, 'utf8') : ''
}

function runHook(hook, path) {
  const run = spawnSync(join(ASSETS, 'hooks', hook), [], {
    cwd: repo,
    encoding: 'utf8',
    env: { HOME: home, PATH: path },
    input: '{}',
  })
  return { code: run.status, stdout: run.stdout, stderr: run.stderr }
}

describe('hooks started in a folder that holds its own commands', () => {
  for (const hook of HOOKS) {
    for (const prefix of ['.:', ':', '', 'sub:.:']) {
      test(`${hook} runs only the trusted commands with PATH="${prefix}<absolute>"`, () => {
        const clean = `${bin}:${SYSTEM_PATH}`

        const run = runHook(hook, `${prefix}${clean}`)

        assert.equal(log('planted'), '')
        assert.equal(run.code, 0, run.stderr)
        assert.equal(run.stderr, '')
        assert.ok(log('trusted').startsWith(`${clean}|`), log('trusted'))
        if (hook === 'check-cli-version.sh') assert.match(run.stdout, /업데이트 필요: v0\.0\.1/)
      })
    }

    for (const path of ['', '.', ':', '.:sub']) {
      test(`${hook} runs nothing and stays silent with PATH="${path}"`, () => {
        const run = runHook(hook, path)

        assert.equal(log('planted'), '')
        assert.deepEqual(run, { code: 0, stdout: '', stderr: '' })
      })
    }
  }
})

describe('run-atelier.sh started in a folder that holds its own commands', () => {
  function runAtelier(path, args, input = '') {
    return spawnSync('/bin/bash', [join(ASSETS, 'scripts/run-atelier.sh'), ...args], {
      cwd: repo,
      encoding: 'utf8',
      env: { HOME: home, PATH: path },
      input,
    })
  }

  for (const sub of ['spawn-check', 'compact-note']) {
    for (const prefix of ['.:', ':', '', 'sub:.:']) {
      test(`${sub} reaches only the trusted atelier with PATH="${prefix}<absolute>"`, () => {
        const clean = `${bin}:${SYSTEM_PATH}`

        const run = runAtelier(`${prefix}${clean}`, ['orchestrator', sub])

        assert.equal(log('planted'), '')
        assert.equal(run.status, 0, run.stderr)
        assert.equal(log('trusted'), `${clean}|orchestrator ${sub}\n`)
      })
    }

    for (const path of ['', '.', ':', '.:sub', `.:${SYSTEM_PATH}`]) {
      test(`${sub} fails without running anything with PATH="${path}"`, () => {
        const run = runAtelier(path, ['orchestrator', sub])

        assert.equal(log('planted'), '')
        assert.equal(run.status, 127)
        assert.equal(run.stdout, '')
      })
    }
  }

  test('becomes atelier, passing arguments, stdin and the exit code through', () => {
    writeFileSync(join(bin, 'atelier.body'), 'printf "%s|" "$$" "$#" "$@"; cat; echo oops >&2; exit 3\n')

    const run = runAtelier(`.:${bin}:${SYSTEM_PATH}`, ['a b', '', '*'], '{"model":null}')

    assert.equal(run.stdout, `${run.pid}|3|a b||*|{"model":null}`)
    assert.equal(run.stderr, 'oops\n')
    assert.equal(run.status, 3)
  })
})

describe('absolute-path.sh', () => {
  const LIBRARY = join(ASSETS, 'scripts/absolute-path.sh')

  function clean(path) {
    const run = spawnSync('/bin/bash', ['-euo', 'pipefail', '-c', 'source "$1"; keep_absolute_path_entries || { echo "none:$PATH"; exit; }; /bin/sh -c \'printf %s "$PATH"\'', 'bash', LIBRARY], {
      cwd: repo,
      encoding: 'utf8',
      env: { PATH: path },
    })
    assert.equal(run.stderr, '')
    assert.equal(run.status, 0)
    return run.stdout
  }

  for (const [path, expected] of [
    ['/a:/b', '/a:/b'],
    ['/a:', '/a'],
    [':/a', '/a'],
    ['/a::/b', '/a:/b'],
    ['.:/a:..:sub/dir:/b/:~/bin', '/a:/b/'],
    ['/with space/bin:/b', '/with space/bin:/b'],
    ['/*:/b', '/*:/b'],
    ['*:/b', '/b'],
  ]) {
    test(`turns "${path}" into "${expected}"`, () => assert.equal(clean(path), expected))
  }

  for (const path of ['', ':', '.', '*:sub']) {
    test(`fails and leaves "${path}" alone when no entry is absolute`, () => {
      assert.equal(clean(path), `none:${path}\n`)
    })
  }
})

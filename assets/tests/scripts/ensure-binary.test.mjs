import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import {
  chmodSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, sep } from 'node:path'
import { afterEach, beforeEach, describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { EQUAL_PAIRS, INVALID_VERSIONS, ORDERED_PAIRS } from './version-pairs.mjs'

const PLUGIN_SRC = fileURLToPath(new URL('../..', import.meta.url))
const PLUGIN_VERSION = JSON.parse(readFileSync(join(PLUGIN_SRC, '.claude-plugin/plugin.json'), 'utf8')).version
const HIGHER = '999.0.0'
const LOWER = '0.0.1'
const SYSTEM_PATH = '/usr/bin:/bin'

let root
let home
let fakeBin
let installDir
let installed
let script
let built

beforeEach(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), 'ensure-binary-')))
  home = join(root, 'home')
  fakeBin = join(root, 'fake-bin')
  installDir = join(home, '.local/bin')
  installed = join(installDir, 'atelier')
  const plugin = join(root, 'plugin')
  script = join(plugin, 'scripts/ensure-binary.sh')
  built = join(plugin, 'cli/target/release/atelier')

  for (const dir of ['scripts', '.claude-plugin']) cpSync(join(PLUGIN_SRC, dir), join(plugin, dir), { recursive: true })
  mkdirSync(join(plugin, 'cli'))
  mkdirSync(home)
  mkdirSync(fakeBin)
  cargoBuilds(versionScript(PLUGIN_VERSION))
})

afterEach(() => rmSync(root, { recursive: true, force: true }))

function versionScript(version) {
  return `#!/bin/sh\necho "atelier ${version}"\n`
}

function executable(file, body) {
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, body)
  chmodSync(file, 0o755)
}

function cargoBuilds(binary) {
  const template = join(root, 'built-template')
  executable(template, binary)
  executable(
    join(fakeBin, 'cargo'),
    `#!/bin/sh
out="$(dirname "$4")/target/release"
mkdir -p "$out" && cp "${template}" "$out/atelier"
`,
  )
}

function failingCommand(name, body = '') {
  executable(join(fakeBin, name), `#!/bin/sh\n${body}\nexit 1\n`)
}

function ensureBinary({ cwd = root, path = `${fakeBin}:${SYSTEM_PATH}` } = {}) {
  assert.ok(realpathSync(home).startsWith(realpathSync(tmpdir()) + sep), `HOME is not temporary: ${home}`)
  const run = spawnSync(script, [], {
    cwd,
    encoding: 'utf8',
    env: { HOME: home, PATH: path },
  })
  return { code: run.status, output: `${run.stdout}${run.stderr}` }
}

function installedVersion() {
  const run = spawnSync(installed, ['--version'], { encoding: 'utf8', env: { HOME: home, PATH: SYSTEM_PATH } })
  return run.stdout?.trim().split(' ').at(-1) ?? 'missing'
}

describe('ensure-binary.sh with the install directory missing from PATH', () => {
  test('keeps a higher installed version', () => {
    executable(installed, versionScript(HIGHER))

    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.equal(installedVersion(), HIGHER)
  })

  test('does not build when the installed version matches', () => {
    executable(installed, versionScript(PLUGIN_VERSION))

    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.equal(existsSync(built), false)
  })

  test('updates a lower installed version', () => {
    executable(installed, versionScript(LOWER))

    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.match(r.output, /updated successfully/)
    assert.equal(installedVersion(), PLUGIN_VERSION)
    assert.deepEqual(readdirSync(installDir), ['atelier'])
  })

  test('installs when nothing is installed', () => {
    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.match(r.output, /installed successfully/)
    assert.equal(installedVersion(), PLUGIN_VERSION)
    assert.deepEqual(readdirSync(installDir), ['atelier'])
  })

  test('installs when atelier exists only in another PATH directory', () => {
    executable(join(fakeBin, 'atelier'), versionScript(HIGHER))

    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.equal(installedVersion(), PLUGIN_VERSION)
  })
})

describe('ensure-binary.sh of an older plugin', () => {
  beforeEach(() => writeFileSync(join(root, 'plugin/.claude-plugin/plugin.json'), '{"version": "0.68.1"}'))

  for (const version of ['1.0.0', '1.0.0-rc.1']) {
    for (const [place, path] of [
      ['on', () => `${installDir}:${fakeBin}:${SYSTEM_PATH}`],
      ['missing from', () => `${fakeBin}:${SYSTEM_PATH}`],
    ]) {
      test(`neither builds nor replaces ${version} with the install directory ${place} PATH`, () => {
        executable(installed, versionScript(version))

        const r = ensureBinary({ path: path() })

        assert.equal(r.code, 0, r.output)
        assert.equal(r.output, `atelier CLI is up to date (v${version}).\n`)
        assert.equal(existsSync(built), false)
        assert.equal(readFileSync(installed, 'utf8'), versionScript(version))
      })
    }
  }
})

describe('ensure-binary.sh ordering versions', () => {
  function pluginIs(version) {
    writeFileSync(join(root, 'plugin/.claude-plugin/plugin.json'), JSON.stringify({ version }))
    cargoBuilds(versionScript(version))
  }

  function assertKept(version) {
    const r = ensureBinary()

    assert.deepEqual(r, { code: 0, output: `atelier CLI is up to date (v${version}).\n` })
    assert.equal(existsSync(built), false)
    assert.equal(readFileSync(installed, 'utf8'), versionScript(version))
  }

  for (const [lower, higher] of ORDERED_PAIRS) {
    test(`updates ${lower} to ${higher}`, () => {
      pluginIs(higher)
      executable(installed, versionScript(lower))

      const r = ensureBinary()

      assert.equal(r.code, 0, r.output)
      assert.match(r.output, /updated successfully/)
      assert.equal(installedVersion(), higher)
    })

    test(`does not lower ${higher} to ${lower}`, () => {
      pluginIs(lower)
      executable(installed, versionScript(higher))

      assertKept(higher)
    })
  }

  for (const [left, right] of EQUAL_PAIRS) {
    for (const [cli, plugin] of [[left, right], [right, left]]) {
      test(`keeps ${cli} for plugin ${plugin}`, () => {
        pluginIs(plugin)
        executable(installed, versionScript(cli))

        assertKept(cli)
      })
    }
  }

  test('rejects a built release candidate when plugin.json has the release', () => {
    pluginIs('1.0.0')
    cargoBuilds(versionScript('1.0.0-rc.1'))
    executable(installed, versionScript(LOWER))

    const r = ensureBinary()

    assert.equal(r.code, 1, r.output)
    assert.equal(installedVersion(), LOWER)
  })

  function cannotCompare(cli, plugin, invalid) {
    const quoted = installed.replaceAll("'", "'\\''")
    const moveAside = [
      "The installed CLI's version is not valid. Move it aside:",
      `  mv -i '${quoted}' '${quoted}.old'`,
      'If atelier.old already exists, use another name.',
    ]
    return [
      `ERROR: Cannot compare installed v${cli} with plugin v${plugin}. ${installed} was not changed.`,
      ...(invalid.cli ? moveAside : []),
      ...(invalid.plugin ? ['The plugin version is not valid. Update the plugin.'] : []),
      'Then run this again.',
      '',
    ].join('\n')
  }

  function moveAsPrinted(output) {
    const command = output.match(/^ {2}(mv .*)$/m)
    assert.ok(command, output)
    const run = spawnSync('/bin/sh', ['-c', command[1]], {
      cwd: root,
      encoding: 'utf8',
      env: { HOME: home, PATH: SYSTEM_PATH },
    })
    assert.equal(run.status, 0, run.stderr)
  }

  const SHELL_NAMES = ["o'neil", 'a$NAME', 'a$(touch ran)', 'a`touch ran`', 'a"; touch ran; "b', `it's a "$NAME" \\ home`]

  for (const [name, printed, shown, folders = []] of [
    ['a carriage return', '1.0.0\r', '1.0.0\r'],
    ['two lines', '1.0.0\n0.68.2', '1.0.0\n0.68.2'],
    ['a build date', '1.0.0 (abc 2026-12-28)', '2026-12-28)'],
    ['no version', 'dev', 'dev', SHELL_NAMES],
  ]) {
    for (const folder of ['home', 'my home', ...folders]) {
      test(`installs anew after following the error for output with ${name} in "${folder}"`, () => {
        home = join(root, folder)
        installDir = join(home, '.local/bin')
        installed = join(installDir, 'atelier')
        pluginIs('1.0.0')
        executable(installed, versionScript(printed))
        const neighbour = join(root, 'a/.local/bin/atelier')
        mkdirSync(dirname(neighbour), { recursive: true })
        writeFileSync(neighbour, 'neighbour')

        const failed = ensureBinary()

        assert.deepEqual(failed, { code: 1, output: cannotCompare(shown, '1.0.0', { cli: true }) })

        moveAsPrinted(failed.output)
        assert.equal(readFileSync(neighbour, 'utf8'), 'neighbour')
        assert.equal(existsSync(join(root, 'ran')), false)
        const r = ensureBinary()

        assert.equal(r.code, 0, r.output)
        assert.match(r.output, /installed successfully/)
        assert.equal(installedVersion(), '1.0.0')
        assert.equal(readFileSync(`${installed}.old`, 'utf8'), versionScript(printed))
      })
    }
  }

  for (const bad of ['dev', '1.0']) {
    test(`keeps the CLI after following the error for plugin "${bad}"`, () => {
      pluginIs(bad)
      executable(installed, versionScript('1.0.0'))

      const failed = ensureBinary()

      assert.deepEqual(failed, { code: 1, output: cannotCompare('1.0.0', bad, { plugin: true }) })

      pluginIs('1.0.0')
      assertKept('1.0.0')
    })
  }

  test('installs anew after following both instructions when both versions are invalid', () => {
    pluginIs('1.0')
    executable(installed, versionScript('dev'))

    const failed = ensureBinary()

    assert.deepEqual(failed, { code: 1, output: cannotCompare('dev', '1.0', { cli: true, plugin: true }) })

    moveAsPrinted(failed.output)
    pluginIs('1.0.0')
    const r = ensureBinary()

    assert.equal(r.code, 0, r.output)
    assert.equal(installedVersion(), '1.0.0')
  })

  for (const bad of INVALID_VERSIONS) {
    for (const [cli, plugin] of [[bad, '1.0.0'], ['1.0.0', bad]]) {
      test(`reports and changes nothing for CLI "${cli}" and plugin "${plugin}"`, () => {
        pluginIs(plugin)
        executable(installed, versionScript(cli))

        const r = ensureBinary()

        assert.equal(r.code, 1, r.output)
        assert.equal(r.output, cannotCompare(cli, plugin, { cli: cli === bad, plugin: plugin === bad }))
        assert.equal(existsSync(built), false)
        assert.equal(readFileSync(installed, 'utf8'), versionScript(cli))
      })
    }
  }

  for (const [state, breakLibrary] of [
    ['missing', file => rmSync(file, { force: true })],
    ['cut short', file => writeFileSync(file, 'compare_versions() {\n')],
    ['empty', file => writeFileSync(file, '')],
  ]) {
    test(`fails without building when version-order.sh is ${state}`, () => {
      breakLibrary(join(root, 'plugin/scripts/version-order.sh'))
      executable(installed, versionScript(LOWER))

      const r = ensureBinary()

      assert.notEqual(r.code, 0, r.output)
      assert.equal(existsSync(built), false)
      assert.equal(installedVersion(), LOWER)
    })
  }
})

describe('ensure-binary.sh when the replacement fails', () => {
  beforeEach(() => executable(installed, versionScript(LOWER)))

  function assertOldBinaryOnly(r) {
    assert.notEqual(r.code, 0, r.output)
    assert.equal(installedVersion(), LOWER)
    assert.deepEqual(readdirSync(installDir), ['atelier'])
  }

  test('keeps the old binary when copying fails partway', () => {
    failingCommand('cp', 'echo partial > "$2"')
    executable(built, versionScript(PLUGIN_VERSION))
    executable(join(fakeBin, 'cargo'), '#!/bin/sh\nexit 0\n')

    assertOldBinaryOnly(ensureBinary())
  })

  test('keeps the old binary when the new one does not run', () => {
    cargoBuilds('#!/bin/sh\nexit 1\n')

    assertOldBinaryOnly(ensureBinary())
  })

  test('keeps the old binary when moving into place fails', () => {
    failingCommand('mv')

    assertOldBinaryOnly(ensureBinary())
  })

  test('rejects a built binary whose version differs from plugin.json', () => {
    cargoBuilds(versionScript(HIGHER))

    assertOldBinaryOnly(ensureBinary())
  })
})

describe('ensure-binary.sh started in a folder that holds its own commands', () => {
  let repo
  let planted

  beforeEach(() => {
    repo = join(root, 'repo')
    planted = join(root, 'planted')
    for (const name of ['awk', 'bash', 'cargo', 'chmod', 'cp', 'dirname', 'grep', 'head', 'mkdir', 'mktemp', 'mv', 'rm', 'rustc', 'sed']) {
      executable(join(repo, name), `#!/bin/sh\necho ${name} >> "${planted}"\n`)
    }
  })

  for (const prefix of ['.:', ':']) {
    test(`builds with the trusted cargo and rustc when PATH starts with "${prefix}"`, () => {
      const compiled = join(root, 'compiled')
      executable(join(fakeBin, 'rustc'), `#!/bin/sh\necho "$PATH" > "${compiled}"\n`)
      const cargo = readFileSync(join(fakeBin, 'cargo'), 'utf8')
      executable(join(fakeBin, 'cargo'), `${cargo}rustc\n`)
      const clean = `${fakeBin}:${SYSTEM_PATH}`

      const r = ensureBinary({ cwd: repo, path: `${prefix}${clean}` })

      assert.equal(existsSync(planted) && readFileSync(planted, 'utf8'), false)
      assert.equal(r.code, 0, r.output)
      assert.equal(readFileSync(compiled, 'utf8'), `${clean}\n`)
      assert.equal(installedVersion(), PLUGIN_VERSION)
    })
  }

  for (const path of ['', '.', ':']) {
    test(`explains itself and runs nothing with PATH="${path}"`, () => {
      const r = ensureBinary({ cwd: repo, path })

      assert.equal(existsSync(planted), false)
      assert.equal(r.code, 1)
      assert.match(r.output, /^ERROR: PATH has no absolute entry/)
      assert.equal(existsSync(installDir), false)
    })
  }
})

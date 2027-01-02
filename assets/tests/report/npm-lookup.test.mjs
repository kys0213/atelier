import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { afterEach, beforeEach, describe, test } from 'node:test'
import { fileURLToPath } from 'node:url'

const SOURCE = fileURLToPath(new URL('../../skills/communicate/scripts/', import.meta.url))

let root
let repo
let bin
let script

beforeEach(() => {
  root = realpathSync(mkdtempSync(path.join(tmpdir(), 'npm-lookup-')))
  repo = path.join(root, 'repo')
  bin = path.join(root, 'bin')
  for (const dir of [repo, bin, path.join(root, 'report')]) mkdirSync(dir)
  // 저장소 밖에 복사해야 import('playwright') 가 개발자의 node_modules 를 찾지 않는다.
  script = path.join(root, 'report/render-report.mjs')
  for (const file of ['render-report.mjs', 'bake.mjs']) copyFileSync(path.join(SOURCE, file), path.join(root, 'report', file))
  writeFileSync(path.join(repo, 'r.html'), '<!doctype html><title>t</title>')
  executable(path.join(repo, 'npm'), 'planted')
  executable(path.join(repo, 'node'), 'planted')
})
afterEach(() => rmSync(root, { recursive: true, force: true }))

function executable(file, trace, interpreter = '/bin/sh') {
  writeFileSync(file, `#!${interpreter}\necho "$PATH" > "${path.join(root, trace)}"\necho "${root}"\n`)
  chmodSync(file, 0o755)
}

const has = (trace) => existsSync(path.join(root, trace))

function render(PATH) {
  const run = spawnSync(process.execPath, [script, 'r.html'], { cwd: repo, encoding: 'utf8', env: { HOME: root, PATH } })
  assert.equal(run.status, 2, run.stderr)
  assert.match(run.stderr, /playwright 를 찾지 못했어요/)
}

describe('render-report started in a folder that holds its own npm', () => {
  for (const prefix of ['.:', ':']) {
    test(`asks the trusted npm when PATH starts with "${prefix}"`, () => {
      executable(path.join(bin, 'npm'), 'npm', '/usr/bin/env node')
      executable(path.join(bin, 'node'), 'trusted')

      render(`${prefix}${bin}`)

      assert.deepEqual([has('planted'), has('trusted')], [false, true])
    })
  }

  for (const PATH of ['', '.', ':']) {
    test(`runs no npm with PATH="${PATH}"`, () => {
      render(PATH)

      assert.equal(has('planted'), false)
    })
  }
})

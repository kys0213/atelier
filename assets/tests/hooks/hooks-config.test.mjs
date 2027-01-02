import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const { hooks } = JSON.parse(readFileSync(new URL('../../hooks/hooks.json', import.meta.url), 'utf8'))

test('every SessionStart command hook is limited to 10 seconds', () => {
  const commands = hooks.SessionStart.flatMap(entry => entry.hooks).filter(hook => hook.type === 'command')

  assert.ok(commands.length > 0)
  for (const hook of commands) assert.equal(hook.timeout, 10, hook.command)
})

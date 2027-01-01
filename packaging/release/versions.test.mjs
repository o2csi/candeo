import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

import { workspaceCrates } from './versions.mjs'

const SCRIPT = fileURLToPath(new URL('./versions.mjs', import.meta.url))
const ROOT = resolve(dirname(SCRIPT), '../..')

/** Runs the check as `release.yml` does, from the root of a repository. */
function check(root, version) {
  const { status, stdout } = spawnSync(process.execPath, [SCRIPT, version], {
    cwd: root,
    encoding: 'utf8',
  })
  return { status, error: stdout.split('\n').find((line) => line.startsWith('::error::')) }
}

/** A repository at 1.2.0, with the files given replacing its own. */
function repository(t, replaced = {}) {
  const root = mkdtempSync(join(tmpdir(), 'candeo-versions-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const files = {
    'package.json': '{ "version": "1.2.0" }',
    'apps/desktop/package.json': '{ "version": "1.2.0" }',
    'packages/effects-api/package.json': '{ "version": "1.2.0" }',
    'apps/desktop/src-tauri/tauri.conf.json': '{ "version": "1.2.0" }',
    'Cargo.toml': '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "1.2.0"\n',
    'Cargo.lock': lock({ 'candeo-desktop': '1.2.0', 'candeo-new': '1.2.0' }),
    ...replaced,
  }
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), text)
  }
  return root
}

/** A `Cargo.lock` with these workspace crates, and one downloaded dependency. */
function lock(crates) {
  const own = Object.entries(crates).map(
    ([name, version]) => `[[package]]\nname = "${name}"\nversion = "${version}"\ndependencies = [\n "serde",\n]\n`,
  )
  const serde =
    '[[package]]\nname = "serde"\nversion = "1.0.9"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n'
  return ['version = 4\n', ...own, serde].join('\n')
}

test('a repository whose files all say the version passes', (t) => {
  assert.deepEqual(check(repository(t), '1.2.0'), { status: 0, error: undefined })
})

test('any workspace crate left behind in Cargo.lock is refused, and named', (t) => {
  const root = repository(t, {
    'Cargo.lock': lock({ 'candeo-desktop': '1.2.0', 'candeo-new': '1.1.0' }),
  })
  assert.deepEqual(check(root, '1.2.0'), {
    status: 1,
    error: '::error::Every version file must say 1.2.0: Cargo.lock:candeo-new',
  })
})

test('a manifest left behind, or without a version, is refused', (t) => {
  const root = repository(t, {
    'apps/desktop/package.json': '{}',
    'Cargo.toml': '[workspace.package]\nversion = "1.1.0"\n',
  })
  assert.deepEqual(check(root, '1.2.0'), {
    status: 1,
    error: '::error::Every version file must say 1.2.0: apps/desktop/package.json, Cargo.toml',
  })
})

test('release-please bumps every workspace crate in Cargo.lock', () => {
  const config = JSON.parse(readFileSync(join(ROOT, 'release-please-config.json'), 'utf8'))
  const { jsonpath } = config.packages['.']['extra-files'].find(({ path }) => path === 'Cargo.lock')
  const bumped = [...jsonpath.matchAll(/@\.name\.value=='([^']+)'/g)].map(([, name]) => name)
  const crates = workspaceCrates(readFileSync(join(ROOT, 'Cargo.lock'), 'utf8')).map(([name]) => name)
  assert.deepEqual(bumped.sort(), crates.sort())
})

test('the files of this repository agree on one version', () => {
  const { version } = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8'))
  assert.deepEqual(check(ROOT, version), { status: 0, error: undefined })
})

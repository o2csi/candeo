// Checks that every file carrying the application's version says the one being
// released. `release.yml` runs it before building anything.
//
//   node packaging/release/versions.mjs 0.23.0      from the repository's root
//
// release-please bumps these files (release-please-config.json), `Cargo.lock`
// through a JSONPath that names each crate: checked here rather than trusted.
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const JSON_FILES = [
  'package.json',
  'apps/desktop/package.json',
  'packages/effects-api/package.json',
  'apps/desktop/src-tauri/tauri.conf.json',
]

/**
 * The workspace's crates in a `Cargo.lock`, as `[name, version]`: the packages
 * without a `source`, which Cargo writes only for what it downloads. Read from
 * the file rather than listed, so a new crate is covered the day it is added.
 */
export function workspaceCrates(lock) {
  const field = (block, name) => new RegExp(`^${name} = "(.*)"`, 'm').exec(block)?.[1]
  return lock
    .split(/^\[\[package\]\]$/m)
    .slice(1)
    .filter((block) => !field(block, 'source'))
    .map((block) => [field(block, 'name'), field(block, 'version')])
}

/** Every place that carries the version, as `[place, version]`. */
function versions() {
  const cargo = readFileSync('Cargo.toml', 'utf8')
  const workspace = cargo.split(/^(?=\[)/m).find((table) => table.startsWith('[workspace.package]'))
  const crates = workspaceCrates(readFileSync('Cargo.lock', 'utf8'))
  if (crates.length === 0) {
    throw new Error('Cargo.lock holds no workspace crate')
  }
  return [
    ...JSON_FILES.map((file) => [file, JSON.parse(readFileSync(file, 'utf8')).version]),
    ['Cargo.toml', /^version = "(.*)"/m.exec(workspace ?? '')?.[1]],
    ...crates.map(([name, version]) => [`Cargo.lock:${name}`, version]),
  ]
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const expected = process.argv[2]
  if (!/^\d+\.\d+\.\d+$/.test(expected ?? '')) {
    console.error('usage: node packaging/release/versions.mjs <version>, as 0.4.0')
    process.exit(2)
  }
  const found = versions()
  for (const [place, version] of found) {
    console.log(`${place} ${version}`)
  }
  const wrong = found.filter(([, version]) => version !== expected).map(([place]) => place)
  if (wrong.length > 0) {
    console.log(`::error::Every version file must say ${expected}: ${wrong.join(', ')}`)
    process.exit(1)
  }
}

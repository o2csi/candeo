// Builds the site into `site/_site`, which the Pages workflow uploads.
//
//   node site/build.mjs
//
// The download links are filled in from the latest release, so the page names a
// version that exists — a page that says "download 0.4.0" a year later is worse
// than one that says nothing. The privacy policy is rendered from `PRIVACY.md`,
// which stays the only copy of it: a policy that exists twice is a policy that
// disagrees with itself. Code is coloured here, and the landing page's keyboard
// runs its example with the engine's helpers, on the geometry the app draws.
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

import hljs from 'highlight.js/lib/core'
import bash from 'highlight.js/lib/languages/bash'
import json from 'highlight.js/lib/languages/json'
import powershell from 'highlight.js/lib/languages/powershell'
import typescript from 'highlight.js/lib/languages/typescript'
import yaml from 'highlight.js/lib/languages/yaml'
import { marked } from 'marked'

hljs.registerLanguage('bash', bash)
hljs.registerLanguage('json', json)
hljs.registerLanguage('powershell', powershell)
hljs.registerLanguage('typescript', typescript)
hljs.registerLanguage('yaml', yaml)

const here = dirname(fileURLToPath(import.meta.url))
const root = resolve(here, '..')
const out = join(here, '_site')

/** The repository, from the workspace manifest, as everything else reads it. */
function repository() {
  const cargo = readFileSync(join(root, 'Cargo.toml'), 'utf8')
  const found = /^repository\s*=\s*"([^"]+)"/m.exec(cargo)
  if (!found) {
    throw new Error('Cargo.toml declares no repository')
  }
  return found[1].replace(/\/$/, '')
}

/**
 * The latest release, or `null` when GitHub cannot be asked — a build without
 * network still produces a page, pointing at the releases list.
 */
/**
 * The newest release carrying the package the Store signed (#305), which a
 * maintainer attaches once the Store has certified it: until then, the release
 * before keeps the link working. `null` when none carries it.
 */
async function signedPackage(repo) {
  const api = repo.replace('https://github.com/', 'https://api.github.com/repos/')
  try {
    const answer = await fetch(`${api}/releases?per_page=10`, {
      headers: { Accept: 'application/vnd.github+json' },
    })
    if (!answer.ok) {
      console.warn(`no releases: GitHub answered ${answer.status}`)
      return null
    }
    for (const release of await answer.json()) {
      const version = release.tag_name.replace(/^v/, '')
      const asset = release.assets.find((a) => a.name === `Candeo_${version}_x64.msix`)
      if (!release.draft && asset) return { version, url: asset.browser_download_url }
    }
    return null
  } catch (e) {
    console.warn(`no releases: ${e}`)
    return null
  }
}

async function latest(repo) {
  const api = repo.replace('https://github.com/', 'https://api.github.com/repos/')
  try {
    const answer = await fetch(`${api}/releases/latest`, {
      headers: { Accept: 'application/vnd.github+json' },
    })
    if (!answer.ok) {
      console.warn(`no latest release: GitHub answered ${answer.status}`)
      return null
    }
    const { tag_name: tag } = await answer.json()
    return typeof tag === 'string' ? tag.replace(/^v/, '') : null
  } catch (e) {
    console.warn(`no latest release: ${e}`)
    return null
  }
}

/**
 * The devices, from the one file that lists them. The landing page shows a
 * short form and `devices.html` the whole of it, both from here: a device
 * described twice is a device described differently.
 */
const devices = JSON.parse(readFileSync(join(here, 'devices.json'), 'utf8'))

/**
 * The supported devices, as a table. Every column is a fact; what a row cannot
 * hold is in the survey it links to, which is the document that has to stay
 * right anyway.
 */
function table(repo) {
  const rows = devices.supported
    .map(
      (device) => `            <tr>
              <td>${device.maker}</td>
              <td>${device.model}</td>
              <td>${device.kind}</td>
              <td>${device.connection}</td>
              <td>${device.lights}</td>
              <td><a href="${repo}/blob/main/${device.protocol}">${device.surveyed}</a></td>
            </tr>`,
    )
    .join('\n')
  return `        <div class="scroller">
          <table class="devices">
            <thead>
              <tr>
                <th>Maker</th>
                <th>Model</th>
                <th>Kind</th>
                <th>Connection</th>
                <th>Lights</th>
                <th>Protocol</th>
              </tr>
            </thead>
            <tbody>
${rows}
            </tbody>
          </table>
        </div>`
}

/**
 * The unverified definitions (`docs/design/device-sdk.md` §9), as tables with
 * a download each: the facts they were derived from say what they are, and
 * the file is served beside the page. Two degrees: a model whose protocol a
 * sibling proved — the Razer keyboards, the Alienware and Dell machines of the
 * AW-ELC — and a family whose protocol comes from OpenRGB alone
 * (`docs/design/other-keyboards.md` §5).
 */
const UNVERIFIED = join(root, 'crates/candeo-device/devices/unverified')
const families = [
  { facts: 'variants.json', vid: '1532', heading: 'Their protocol proved on a sibling' },
  { facts: 'alienfx.facts.json', vid: '187c' },
  { facts: 'steelseries.facts.json', vid: '1038', heading: 'Their protocol to verify too' },
  { facts: 'logitech.facts.json', vid: '046d' },
  { facts: 'asus.facts.json', vid: '0b05' },
  { facts: 'hyperx.facts.json' },
].map((f) => ({
  ...f,
  variants: JSON.parse(readFileSync(join(UNVERIFIED, f.facts), 'utf8')).variants.map((v) => ({ ...v, vid: v.vid ?? f.vid })),
}))

function toVerify(repo) {
  // A family without a heading shares the table of the one before it.
  const degrees = []
  for (const f of families) {
    if (f.heading) degrees.push({ heading: f.heading, variants: [] })
    degrees.at(-1).variants.push(...f.variants)
  }
  return degrees.map((d) => `        <h3>${d.heading}</h3>\n${familyTable(repo, d)}`).join('\n')
}

/**
 * The report form for a definition, the answer already given (#300): in the
 * title, which GitHub always fills, and in the form's own list, which it fills
 * when it takes the value from the address.
 */
function report(repo, v, lights) {
  const answer = lights ? 'Yes, every key follows the effect' : 'No, nothing changes'
  const title = `Device: ${v.name}, ${lights ? 'it lights' : 'it does not light'}`
  const query = [
    'template=device-report.yml',
    `title=${encodeURIComponent(title)}`,
    `definition=${encodeURIComponent(v.file)}`,
    `result=${encodeURIComponent(answer)}`,
  ].join('&amp;')
  return `${repo}/issues/new?${query}`
}

function familyTable(repo, family) {
  const rows = family.variants
    .map(
      (v) => `            <tr>
              <td>${v.name}</td>
              <td class="mono">${v.vid}:${v.pid}</td>
              <td>${v.connection}</td>
              <td><a href="devices/${v.file}" download>${v.file}</a></td>
              <td class="answers"><a href="${report(repo, v, true)}">It lights</a> · <a href="${report(repo, v, false)}">It doesn't</a></td>
            </tr>`,
    )
    .join('\n')
  return `        <div class="scroller">
          <table class="devices">
            <thead>
              <tr>
                <th>Model</th>
                <th>Ids</th>
                <th>Connection</th>
                <th>Definition</th>
                <th>Does it light?</th>
              </tr>
            </thead>
            <tbody>
${rows}
            </tbody>
          </table>
        </div>`
}

const repo = repository()
const version = await latest(repo)
const signed = await signedPackage(repo)
const releases = `${repo}/releases`

/** Text as a page holds it, so that `<`, `>` and `&` stay text. */
const escaped = (text) =>
  text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')

/**
 * The documentation's pages, in the order the bar lists them: what someone using
 * Candeo reads, then what someone building on it reads.
 */
const PAGES = [
  ['install.html', 'Install'],
  ['devices.html', 'Devices'],
  ['automations.html', 'Rules'],
  ['signals.html', 'Signals'],
  ['sound.html', 'Sound'],
  ['games.html', 'Games'],
  ['assistants.html', 'Assistants'],
  ['sdk.html', 'Build on Candeo'],
  ['effects.html', 'Write an effect'],
  ['devices-guide.html', 'Describe a device'],
]

/**
 * The bar at the top of every page, the page itself marked. The landing page
 * has no way back to itself to offer.
 */
function nav(name) {
  const links = PAGES.map(
    ([page, title]) =>
      `        <a href="${page}"${page === name ? ' aria-current="page"' : ''}>${title}</a>`,
  ).join('\n')
  return `      <nav class="docs" aria-label="Candeo">
${name === 'index.html' ? '' : '        <a class="home" href="./">← Candeo</a>\n'}${links}
      </nav>`
}

/** One footer for every page. */
const footer = `    <footer>
      <a href="./">Candeo</a>
      <a href="install.html">Install</a>
      <a href="sdk.html">Build on Candeo</a>
      <a href="${repo}">Source</a>
      <a href="privacy.html">Privacy</a>
      <a href="${repo}/issues">Issues</a>
      <span class="spacer"></span>
      <span>GPL-3.0-only · <a href="https://www.o2csi.com">O2CSI</a></span>
      <p class="legal">
        Razer, Alienware, Dell and every other product name belong to their owners. Candeo is
        affiliated with none of them.
      </p>
    </footer>`

/**
 * The definition the guide walks through, read from the file Candeo ships: a
 * copy in the page would drift from the one the tests replay.
 */
const zonesDefinition = escaped(
  readFileSync(join(root, 'crates/candeo-device/devices/alienware-m18-r1-zones.json'), 'utf8')
    .replaceAll('\r\n', '\n')
    .trimEnd(),
)

const values = {
  version: version ?? 'the latest version',
  releaseUrl: version ? `${releases}/tag/v${version}` : releases,
  packageUrl: signed?.url ?? 'https://apps.microsoft.com/detail/9MXFM8QT1X7P',
  packageVersion: signed?.version ?? '',
  repository: repo,
  devices: table(repo),
  toVerify: toVerify(repo),
  footer,
  zonesDefinition,
}

rmSync(out, { recursive: true, force: true })
mkdirSync(join(out, 'live'), { recursive: true })

const entities = { lt: '<', gt: '>', amp: '&', quot: '"', '#39': "'", '#x27': "'" }

/** The text a block says, from the escaped form the page holds it in. */
function unescaped(html, where) {
  if (/<[a-z/]/i.test(html)) {
    throw new Error(`${where}: a code block holds markup, which highlighting would lose`)
  }
  return html.replaceAll(/&(lt|gt|amp|quot|#39|#x27);/g, (_, name) => entities[name])
}

/** The value of one attribute, or `undefined`. */
function attribute(attributes, name) {
  return new RegExp(`\\b${name}="([^"]*)"`).exec(attributes)?.[1]
}

/**
 * Examples to run in the page are written out beside `live/api.mjs`, the
 * engine's own helpers, as `.mjs` so the build can import them too. They must be
 * plain JavaScript already: one that grows a type annotation fails here, when
 * the build imports it, not in a visitor's browser.
 */
const runnable = new Map()

/**
 * Colours the code blocks when the page is built, so the page itself carries no
 * highlighter. TypeScript unless the block says otherwise with `data-lang`;
 * `data-file` names the block above it, `data-run` also writes it out to run.
 */
function highlighted(page, name) {
  const block = /<pre([^>]*)>(?:<code>)?([\s\S]*?)(?:<\/code>)?<\/pre>/g
  const command = /<div class="command"([^>]*)>([\s\S]*?)<\/div>/g
  return page
    .replaceAll(block, (_, attributes, html) => {
      const text = unescaped(html, name)
      const language = attribute(attributes, 'data-lang') ?? 'typescript'
      const file = attribute(attributes, 'data-file')
      const run = attribute(attributes, 'data-run')
      if (run) {
        runnable.set(run, text)
      }
      const code = hljs.highlight(text, { language }).value
      const kept = attributes.replaceAll(/\s*data-(?:lang|file|run)="[^"]*"/g, '')
      const pre = `<pre${kept}><code class="hljs language-${language}">${code}</code></pre>`
      return file ? `<div class="code"><div class="file">${file}</div>${pre}</div>` : pre
    })
    .replaceAll(command, (_, attributes, html) => {
      const language = attribute(attributes, 'data-lang') ?? 'bash'
      const code = hljs.highlight(unescaped(html, name), { language }).value
      return `<div class="command">${code}</div>`
    })
}

/** Where the site is served: the project page of the repository's owner. */
const [, owner, project] = /github\.com\/([^/]+)\/([^/]+)$/.exec(repo)
const SITE = `https://${owner}.github.io/${project}/`

/** A page's address, the landing page being the folder itself. */
const address = (name) => SITE + (name === 'index.html' ? '' : name)

/**
 * What a link to the page shows where it is shared, and the one address a
 * search engine should keep for it. Read from the page's own title and
 * description, so the card never says something the page does not.
 */
function shared(page, name) {
  const title = /<title>([^<]+)<\/title>/.exec(page)?.[1]
  const description = /<meta\s+name="description"\s+content="([^"]+)"/.exec(page)?.[1]
  if (!title || !description) {
    throw new Error(`${name}: a page needs a title and a description`)
  }
  const tags = `    <link rel="canonical" href="${address(name)}" />
    <meta name="theme-color" content="#14131a" />
    <meta property="og:type" content="website" />
    <meta property="og:site_name" content="Candeo" />
    <meta property="og:title" content="${title}" />
    <meta property="og:description" content="${description}" />
    <meta property="og:url" content="${address(name)}" />
    <meta property="og:image" content="${SITE}assets/social.png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta name="twitter:card" content="summary_large_image" />
`
  return page.replace('  </head>', `${tags}  </head>`)
}

/** One page, with what it asks for filled in. */
function render(name) {
  const own = { ...values, nav: nav(name) }
  const page = readFileSync(join(here, name), 'utf8').replaceAll(/\{\{(\w+)\}\}/g, (_, key) => {
    if (!(key in own)) {
      throw new Error(`${name} asks for an unknown {{${key}}}`)
    }
    return own[key]
  })
  writeFileSync(join(out, name), shared(highlighted(page, name), name))
}

/**
 * The keyboard the landing page lights, read from its definition — the one
 * place its geometry is written, and the one the application reads
 * (`crates/candeo-device/devices/`): a copy here would be a second drawing, and
 * would drift without a sound.
 */
function keyboard() {
  const file = 'crates/candeo-device/devices/razer-deathstalker-v2-pro.json'
  const d = JSON.parse(readFileSync(join(root, file), 'utf8'))
  const { rows, cols, items } = d.lights
  const keys = items.map(({ row, col, rect: [x, y, w, h] }) => ({
    // A position is a row after another: what the engine hands an effect.
    index: row * cols + col,
    row,
    col,
    x,
    y,
    w,
    h,
  }))
  // A key per lit position, which the definition's tests check: a count off
  // means the file is not the one this page was written against.
  if (keys.length !== 106) {
    throw new Error(`${file}: ${keys.length} keys, 106 expected`)
  }
  return { name: d.name, rows, cols, frameLen: rows * cols, keys }
}

render('index.html')
render('devices.html')
render('automations.html')
render('signals.html')
render('sound.html')
render('effects.html')
render('install.html')
render('sdk.html')
render('devices-guide.html')
render('games.html')
render('assistants.html')

// The policy, rendered from the one copy of it.
const policy = marked.parse(readFileSync(join(root, 'PRIVACY.md'), 'utf8'))
writeFileSync(
  join(out, 'privacy.html'),
  shared(
    `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Candeo — privacy policy</title>
    <meta name="description" content="Candeo collects nothing, sends nothing, and has no accounts." />
    <link rel="icon" href="assets/icon.png" />
    <link rel="stylesheet" href="style.css" />
  </head>
  <body>
    <main class="policy">
${nav('privacy.html')}
${policy}
    </main>

${footer}
  </body>
</html>
`,
    'privacy.html',
  ),
)

// The pages, for a search engine given this address. No `robots.txt`: one is
// only read at the root of a host, and this site is a folder of its owner's.
const served = ['index.html', ...PAGES.map(([page]) => page), 'privacy.html']
writeFileSync(
  join(out, 'sitemap.xml'),
  `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${served.map((name) => `  <url><loc>${address(name)}</loc></url>`).join('\n')}
</urlset>
`,
)

// What the landing page runs: the example as written, the engine's helpers, the
// keyboard. Each example is imported and drawn once here, so a page that would
// throw in the browser fails the build instead.
const layout = keyboard()
writeFileSync(join(out, 'live', 'layout.json'), JSON.stringify(layout))
cpSync(join(root, 'apps/desktop/src-tauri/src/runtime/api.js'), join(out, 'live', 'api.mjs'))
for (const [name, text] of runnable) {
  const file = join(out, 'live', `${name}.mjs`)
  writeFileSync(file, text.replace(`from '@candeo/effects-api'`, `from './api.mjs'`))
  const { default: effect } = await import(pathToFileURL(file).href)
  const lit = new Set()
  effect.render({ layout, time: 1, params: {}, frame: { set: (key) => lit.add(key.index) } })
  if (lit.size !== layout.keys.length) {
    throw new Error(`${name}: ${lit.size} keys lit of ${layout.keys.length}`)
  }
}

// The schema device definitions name in `$schema`, served where they look for
// it: an editor completes and checks a definition against it.
cpSync(
  join(root, 'crates/candeo-device/devices/device-definition.schema.json'),
  join(out, 'device-definition.schema.json'),
)

// The unverified definitions, to download into Documents\candeo\devices.
mkdirSync(join(out, 'devices'), { recursive: true })
for (const v of families.flatMap((f) => f.variants)) {
  cpSync(join(UNVERIFIED, v.file), join(out, 'devices', v.file))
}

cpSync(join(here, 'style.css'), join(out, 'style.css'))
cpSync(join(here, 'copy.js'), join(out, 'copy.js'))
cpSync(join(here, 'live.js'), join(out, 'live.js'))
cpSync(join(here, 'filter.js'), join(out, 'filter.js'))
cpSync(join(here, 'assets'), join(out, 'assets'), { recursive: true })

// The Store's screenshots, shown on the landing page too: one capture of a
// screen, not two that age apart.
const SHOTS = join(root, 'packaging/store/screenshots/en-us')
for (const [shot, name] of [
  ['03-regions.png', 'regions.png'],
  ['04-automations.png', 'rules.png'],
  ['07-editor.png', 'editor-store.png'],
]) {
  cpSync(join(SHOTS, shot), join(out, 'assets', name))
}

// The typefaces, served from here: a page that says nothing is sent anywhere
// asks no other host for its fonts. `style.css` names these files.
mkdirSync(join(out, 'fonts'), { recursive: true })
for (const [family, weights] of [
  ['ibm-plex-sans', [400, 500, 600]],
  ['jetbrains-mono', [400, 500]],
]) {
  for (const weight of weights) {
    const file = `${family}-latin-${weight}-normal.woff2`
    cpSync(join(root, 'node_modules/@fontsource', family, 'files', file), join(out, 'fonts', file))
  }
}

console.log(`${out} — ${values.version}`)

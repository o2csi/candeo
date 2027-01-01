// Takes the Store's screenshots, and the site's gallery, from the running app.
//
//   pnpm tauri dev, started with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222
//   node packaging/store/screenshots/capture.mjs <candeo.exe> [--gallery]
//
// Drives the window over the WebView2 debugging protocol: it sets the viewport,
// the theme and each language in turn, clicks through the screens, and writes
// `<locale>/NN-name.png` beside this file (and `site/assets/gallery.png` with
// --gallery). `<candeo.exe>` is the executable running: an assistant is played
// through its `--mcp`, for the request it makes, which is then refused. What it
// shows is what this computer has: the devices plugged in and their effects, and
// in *Activity* what changed since the app started: change something first. The
// language the app had is restored; so are assistants, on or off, the split of a
// device and the folding of *Yours*, which is folded so that no personal effect
// shows. Look at every image before committing it: no serial number, path or
// name may appear.
import { spawn } from 'node:child_process'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = join(HERE, '..', '..', '..')
const STORE = { width: 1440, height: 900, theme: 'dark' }
const GALLERY = { width: 1280, height: 1300, theme: 'light' }

// The Store's locale for each language of the interface.
const LOCALES = { en: 'en-us', fr: 'fr-fr', es: 'es-es', de: 'de-de', pt: 'pt-br', zh: 'zh-cn', ja: 'ja-jp' }

/** The labels clicked, in the interface's own words: the catalogs'. */
function labels(language) {
  const c = JSON.parse(readFileSync(join(ROOT, 'apps', 'desktop', 'src', 'locales', `${language}.json`), 'utf8'))
  // *All · 61*: the count is not part of what is looked for.
  const before = (text) => text.split('{n}')[0].trim()
  return {
    ...c.app.tabs,
    refuse: c.assistantRequest.refuse,
    split: c.devices.split,
    all: before(c.devices.all),
    plugged: before(c.devices.pluggedIn),
    view: c.effects.viewCode,
    back: c.editor.back,
    yours: c.effects.groups.user,
    examples: c.automations.addExamples,
    remove: c.effects.delete,
  }
}
const LABELS = Object.fromEntries(Object.keys(LOCALES).map((language) => [language, labels(language)]))

async function connect() {
  const pages = await (await fetch('http://127.0.0.1:9222/json')).json()
  const page = pages.find((p) => p.type === 'page')
  if (!page) throw new Error('no page on port 9222: start the app with remote debugging')
  const ws = new WebSocket(page.webSocketDebuggerUrl)
  const pending = new Map()
  let id = 0
  ws.onmessage = (event) => {
    const message = JSON.parse(event.data)
    pending.get(message.id)?.(message)
    pending.delete(message.id)
  }
  await new Promise((resolve) => (ws.onopen = resolve))
  const send = (method, params = {}) =>
    new Promise((resolve) => {
      pending.set(++id, resolve)
      ws.send(JSON.stringify({ id, method, params }))
    })
  const run = async (expression) =>
    (await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })).result?.result?.value
  return { ws, send, run }
}

/** Turns assistants on or off, and says what they were. */
const assistants = (cdp, on) =>
  cdp.run(`(async () => { const call = window.__TAURI_INTERNALS__.invoke
    const was = (await call('get_mcp')).enabled; if (was !== ${on}) await call('set_mcp', { enabled: ${on} }); return was })()`)

/** An assistant that asks to light the Razer: the window shows its request. Returns how to end it. */
function assistantAsks(exe) {
  const relay = spawn(exe, ['--mcp'], { stdio: ['pipe', 'ignore', 'ignore'] })
  const send = (message) => relay.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', ...message })}\n`)
  send({ id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'Claude', version: '1' } } })
  send({ method: 'notifications/initialized' })
  const device = { vid: 0x1532, pid: 0x0292 }
  send({ id: 2, method: 'tools/call', params: { name: 'apply_effect', arguments: { device, effect: 'shipped:Radial wave' } } })
  return () => relay.stdin.end()
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

function actions({ run, send }, L) {
  const js = (body) => run(`(() => { ${body} })()`)
  const click = async (text, wait = 800, exact = false) => {
    const done = await js(`
      const t = ${JSON.stringify(text)}
      const all = [...document.querySelectorAll('button, a, label, [role=button], [role=tab], li')]
      const el = all.find(e => e.textContent.trim() === t) || (!${exact} && all.find(e => e.textContent.trim().startsWith(t)))
      if (!el) return false
      el.scrollIntoView({ block: 'center' }); el.click(); return true`)
    await sleep(wait)
    return done
  }
  return {
    click,
    // Its exact words: in Settings, others start with them, *Volver a ver la guía* or *Zurücksetzen*.
    back: (wait) => click(L.back, wait, true),
    nav: async (tab) => {
      await js(`const e = [...document.querySelectorAll('header a, header button, nav a, nav button')].find(e => e.textContent.trim() === ${JSON.stringify(tab)}); e && e.click()`)
      await sleep(1000)
    },
    device: async (pattern) => {
      await js(`const b = [...document.querySelectorAll('button.entry')].find(b => ${pattern}.test(b.textContent.trim())); b && b.click()`)
      await sleep(800)
    },
    split: async (want) => {
      const was = await js(`
        const l = [...document.querySelectorAll('label')].find(e => e.textContent.includes(${JSON.stringify(L.split)}))
        const i = l && l.querySelector('input'); if (!i) return null
        const was = i.checked; if (was !== ${want}) l.click(); return was`)
      await sleep(2000)
      return was
    },
    yours: async (open) => {
      const was = await js(`
        const b = [...document.querySelectorAll('button.group')].find(b => b.textContent.trim().toLowerCase() === ${JSON.stringify(L.yours.toLowerCase())})
        if (!b) return null
        const was = b.getAttribute('aria-expanded') === 'true'; if (was !== ${open}) b.click(); return was`)
      await sleep(400)
      return was
    },
    // The Games tab shows only while Valve's integration is on (Settings).
    valve: async (on) => {
      const was = await js(`const l = [...document.querySelectorAll('label')].find(e => /Valve/.test(e.textContent))
        const i = l && l.querySelector('input'); if (!i) return null
        const was = i.checked; if (was !== ${on}) l.click(); return was`)
      await sleep(1500)
      return was
    },
    language: async (code) => {
      const was = await js(`
        const s = [...document.querySelectorAll('select')].find(s => [...s.options].some(o => o.value === 'fr'))
        if (!s) return null
        const was = s.value; s.value = ${JSON.stringify(code)}; s.dispatchEvent(new Event('change', { bubbles: true })); return was`)
      await sleep(1500)
      return was
    },
    shot: async (path) => {
      await sleep(600)
      const { result } = await send('Page.captureScreenshot', { format: 'png' })
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, Buffer.from(result.data, 'base64'))
      console.log('wrote', path)
    },
  }
}

async function view(cdp, { width, height, theme }) {
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  await cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: theme }] })
  await sleep(800)
}

async function storeSet(cdp, lang, exe) {
  const L = LABELS[lang]
  const a = actions(cdp, L)
  const out = (name) => join(HERE, LOCALES[lang], name)
  await a.back()
  await a.nav(L.devices)
  const wasSplit = await a.split(false)
  await a.nav(L.effects)
  const wasOpen = await a.yours(false)
  await a.device(/^Razer DeathStalker/)
  await a.click('Diagonal wave', 2500)
  await a.shot(out('01-effects.png'))
  // The keyboard's own layers, its top one selected: give it some before running this.
  const layered = await cdp.run(`(() => { const b = document.querySelector('.lrow:not(.base) .pick'); b && b.click(); return !!b })()`)
  if (!layered) throw new Error('the Razer has no layer to show: add one in Effects')
  await sleep(2500)
  await a.shot(out('02-layers.png'))
  await a.device(/^Alienware m18 R1(?!\s*zones)/)
  // Each device shows its own list, unfolded again.
  await a.yours(false)
  await a.click('Radial wave', 2500)
  await a.shot(out('03-laptop-keyboard.png'))
  await a.nav(L.devices)
  await a.split(true)
  await a.nav(L.effects)
  await a.yours(false)
  await cdp.run(`(() => { const b = [...document.querySelectorAll('button')].find(b => /^\\s*Logo/.test(b.textContent)); b && b.click() })()`)
  await sleep(1000)
  // A region shows its own list, unfolded again.
  await a.yours(false)
  await a.click('Color wheel', 2500)
  await a.shot(out('04-regions.png'))
  await a.nav(L.devices)
  await a.split(wasSplit ?? false)
  await a.nav(L.automations)
  // With no rule, the examples are added for the picture, then deleted again.
  const examples = await a.click(L.examples, 1500)
  await a.shot(out('05-automations.png'))
  if (examples) for (let i = 0; i < 20 && (await a.click(L.remove, 600)); i++);
  await a.nav(L.games)
  await a.shot(out('06-games.png'))
  await a.nav(L.devices)
  await a.click(L.all, 1500)
  await a.shot(out('07-devices.png'))
  await a.click(L.plugged)
  await a.nav(L.effects)
  await a.yours(false)
  await a.device(/^Razer DeathStalker/)
  await a.click('Diagonal wave')
  await a.click(L.view, 3000)
  await a.shot(out('08-editor.png'))
  await a.back()
  await a.nav(L.activity)
  await a.shot(out('09-activity.png'))
  await a.nav(L.effects)
  const leave = assistantAsks(exe)
  await sleep(4000)
  const asked = await cdp.run(`!!document.querySelector('dialog[open] .who')`)
  if (asked) await a.shot(out('10-assistants.png'))
  const refused = asked && (await a.click(L.refuse))
  leave()
  if (!refused) throw new Error('the request of an assistant did not show')
  if (wasOpen !== null) await a.yours(wasOpen)
}

/** Settings, by its name in any language. */
async function toSettings(cdp) {
  await cdp.run(`(() => { const e = [...document.querySelectorAll('header a, header button, nav a, nav button')].find(e => ${JSON.stringify(Object.values(LABELS).map((l) => l.settings))}.includes(e.textContent.trim())); e && e.click() })()`)
  await sleep(1200)
}

async function main() {
  const gallery = process.argv.includes('--gallery')
  const exe = process.argv.slice(2).find((argument) => !argument.startsWith('--'))
  if (!exe) throw new Error('usage: capture.mjs <candeo.exe> [--gallery]')
  const cdp = await connect()
  // The picture is of the request: without one, the effect would be applied.
  // Read before anything is changed; an unreadable setting stops it too.
  if ((await cdp.run(`window.__TAURI_INTERNALS__.invoke('get_mcp').then((mcp) => mcp.lightingWithoutAsking)`)) !== false)
    throw new Error('assistants light without asking, or the setting could not be read: see Assistants in Settings')
  const en = actions(cdp, LABELS.en)
  // The app's language and Valve's integration, whatever they are, to come back to them.
  for (const { back } of Object.values(LABELS)) await en.click(back, 100, true)
  await toSettings(cdp)
  const was = await en.language('en')
  if (was === null) throw new Error('the language setting was not found in Settings')
  const valve = await en.valve(true)
  const mcp = await assistants(cdp, true)
  try {
    if (gallery) {
      await view(cdp, GALLERY)
      const L = LABELS.en
      await en.nav(L.effects)
      const wasOpen = await en.yours(false)
      await en.device(/^Razer DeathStalker/)
      await en.click('Diagonal wave', 2500)
      await en.shot(join(ROOT, 'site', 'assets', 'gallery.png'))
      if (wasOpen !== null) await en.yours(wasOpen)
    }
    await view(cdp, STORE)
    for (const lang of Object.keys(LOCALES)) {
      if (lang !== 'en') {
        await toSettings(cdp)
        await en.language(lang)
      }
      await storeSet(cdp, lang, exe)
      if (lang !== 'en') {
        await toSettings(cdp)
        await en.language('en')
      }
    }
  } finally {
    await toSettings(cdp)
    if (valve !== null) await en.valve(valve)
    await assistants(cdp, mcp)
    await en.language(was)
    await cdp.send('Emulation.clearDeviceMetricsOverride')
    await cdp.send('Emulation.setEmulatedMedia', { features: [] })
    cdp.ws.close()
  }
}

main().catch((error) => {
  console.error(error.message)
  process.exit(1)
})

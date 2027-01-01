// Sends the listings and the screenshots of this folder to the Microsoft Store.
//
//   node packaging/store/submit-listing.mjs <tag> [--dry-run]
//   node packaging/store/submit-listing.mjs --release <version>
//
// Through Partner Center's submission API rather than `msstore`, which uploads
// no image and takes a submission as an argument: Windows limits a command line
// to 32,767 characters, and seven languages hold more.
//
// `--release` writes the texts into the draft a release just made with its
// package (release.yml), and leaves sending it to the release. A language the
// Store does not list yet is left out: it needs screenshots.
//
// With a tag, the texts and the screenshots go between releases, without a
// package (store-listing.yml): v0.22.0 shipped with a listing that did not name
// its features. A language the Store does not list yet is added. A submission is
// created from the last published one, the listings and the screenshots written
// into it, the images sent as one ZIP to the submission's upload URL, then the
// submission is committed and followed until Partner Center takes it: what
// comes next, up to certification, is read there. With --dry-run, everything but the commit, then the
// draft is deleted. A submission this script created and could not commit is
// deleted too, so that none is left half done.
//
// Reads TENANT_ID, CLIENT_ID, CLIENT_SECRET and PRODUCT_ID from the environment.
import { readFileSync, readdirSync, existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { crc32 } from 'node:zlib'

import { NO_NEWS, applyListings, listingsOf, readListings } from './listing.mjs'

const HERE = dirname(fileURLToPath(import.meta.url))
const SCREENSHOTS = join(HERE, 'screenshots')
const API = 'https://manage.devcenter.microsoft.com/v1.0/my/applications'
// Partner Center takes up to ten desktop screenshots per language.
const SCREENSHOTS_MAX = 10

/** The key of `object` equal to `name` ignoring case: the API answers in camelCase. */
function keyOf(object, name) {
  return Object.keys(object ?? {}).find((key) => key.toLowerCase() === name.toLowerCase())
}

/** The screenshots kept here, by Store locale (`en-us`), in the order they are shown. */
export function readScreenshots(folder = SCREENSHOTS) {
  if (!existsSync(folder)) return {}
  return Object.fromEntries(
    readdirSync(folder, { withFileTypes: true })
      .filter((entry) => entry.isDirectory() && /^[a-z]{2}-[a-z]{2}$/.test(entry.name))
      .map((entry) => {
        const files = readdirSync(join(folder, entry.name)).filter((name) => /\.png$/.test(name)).sort()
        if (files.length > SCREENSHOTS_MAX) {
          throw new Error(`${entry.name}: ${files.length} screenshots, the Store takes ${SCREENSHOTS_MAX}`)
        }
        return [entry.name, files.map((name) => join(folder, entry.name, name))]
      })
      .filter(([, files]) => files.length > 0),
  )
}

/**
 * The submission with a listing for each locale of `locales` it lacks, copied
 * from the English one for what is the same everywhere (site, support, licence).
 * Its images, its *What's new* and what it says per platform are left out: they
 * are another language's.
 */
export function addLocales(submission, locales) {
  const updated = structuredClone(submission)
  const byLanguage = updated[keyOf(updated, 'listings')] ?? {}
  const english = byLanguage[keyOf(byLanguage, 'en-us')]
  if (!english) throw new Error('the submission has no en-us listing to start a language from')
  const added = locales.filter((locale) => !keyOf(byLanguage, locale))
  for (const locale of added) {
    const listing = structuredClone(english)
    const base = listing[keyOf(listing, 'baseListing')]
    base[keyOf(base, 'images') ?? 'images'] = []
    base[keyOf(base, 'releaseNotes') ?? 'releaseNotes'] = ''
    listing[keyOf(listing, 'platformOverrides') ?? 'platformOverrides'] = {}
    byLanguage[locale] = listing
  }
  return { submission: updated, added }
}

/**
 * The submission with each language's screenshots replaced: the ones it has
 * marked for deletion, the new ones pending upload, named as they will sit in
 * the ZIP. Flat names (`en-us-01-effects.png`) rather than folders: the API's
 * examples disagree on the separator, and a flat name has none. Returns the
 * entries the ZIP must hold, and the locales the submission does not list.
 */
export function applyScreenshots(submission, byLocale) {
  const updated = structuredClone(submission)
  const entries = []
  const skipped = []
  const byLanguage = updated[keyOf(updated, 'listings')] ?? {}
  for (const [locale, paths] of Object.entries(byLocale)) {
    const localeKey = keyOf(byLanguage, locale)
    const base = localeKey && byLanguage[localeKey][keyOf(byLanguage[localeKey], 'baseListing')]
    if (!base) {
      skipped.push(locale)
      continue
    }
    const imagesKey = keyOf(base, 'images') ?? 'images'
    const kept = (base[imagesKey] ?? []).map((image) =>
      image[keyOf(image, 'imageType')] === 'Screenshot'
        ? { ...image, [keyOf(image, 'fileStatus') ?? 'fileStatus']: 'PendingDelete' }
        : image,
    )
    const added = paths.map((path) => {
      const name = `${locale}-${path.split(/[\\/]/).pop()}`
      entries.push({ name, path })
      return { fileName: name, fileStatus: 'PendingUpload', imageType: 'Screenshot', description: '' }
    })
    base[imagesKey] = [...kept, ...added]
  }
  return { submission: updated, entries, skipped }
}

/**
 * A ZIP of `files` ({ name, data }), stored without compression: PNG files do
 * not shrink, and the format stays a few lines that a test can read back.
 */
export function storedZip(files) {
  const parts = []
  const directory = []
  let offset = 0
  for (const { name, data } of files) {
    const nameBytes = Buffer.from(name)
    const crc = crc32(data)
    const local = Buffer.alloc(30)
    local.writeUInt32LE(0x04034b50, 0)
    local.writeUInt16LE(20, 4)
    local.writeUInt16LE(0x21, 12) // 1980-01-01: no date is part of what is sent
    local.writeUInt32LE(crc, 14)
    local.writeUInt32LE(data.length, 18)
    local.writeUInt32LE(data.length, 22)
    local.writeUInt16LE(nameBytes.length, 26)
    parts.push(local, nameBytes, data)

    const central = Buffer.alloc(46)
    central.writeUInt32LE(0x02014b50, 0)
    central.writeUInt16LE(20, 4)
    central.writeUInt16LE(20, 6)
    central.writeUInt16LE(0x21, 14)
    central.writeUInt32LE(crc, 16)
    central.writeUInt32LE(data.length, 20)
    central.writeUInt32LE(data.length, 24)
    central.writeUInt16LE(nameBytes.length, 28)
    central.writeUInt32LE(offset, 42)
    directory.push(central, nameBytes)
    offset += 30 + nameBytes.length + data.length
  }
  const centralBytes = Buffer.concat(directory)
  const end = Buffer.alloc(22)
  end.writeUInt32LE(0x06054b50, 0)
  end.writeUInt16LE(files.length, 8)
  end.writeUInt16LE(files.length, 10)
  end.writeUInt32LE(centralBytes.length, 12)
  end.writeUInt32LE(offset, 16)
  return Buffer.concat([...parts, centralBytes, end])
}

async function token({ TENANT_ID, CLIENT_ID, CLIENT_SECRET }) {
  const response = await fetch(`https://login.microsoftonline.com/${TENANT_ID}/oauth2/token`, {
    method: 'POST',
    body: new URLSearchParams({
      grant_type: 'client_credentials',
      client_id: CLIENT_ID,
      client_secret: CLIENT_SECRET,
      resource: 'https://manage.devcenter.microsoft.com',
    }),
  })
  if (!response.ok) throw new Error(`no token: HTTP ${response.status}`)
  return (await response.json()).access_token
}

function client(bearer, product) {
  return async (method, path = '', body) => {
    const response = await fetch(`${API}/${product}${path}`, {
      method,
      headers: { Authorization: `Bearer ${bearer}`, 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
    const text = await response.text()
    if (!response.ok) throw new Error(`${method} ${path || '/'}: HTTP ${response.status} ${text.slice(0, 500)}`)
    return text ? JSON.parse(text) : null
  }
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

/**
 * The last published submission with the texts and the screenshots of this
 * folder. A language it lists keeps the *What's new* it has, which may have been
 * written by hand; one it does not list is added when it has screenshots, with
 * `notes`, by locale, for its *What's new*. Returns the ZIP's entries too, and
 * what to say in the log.
 */
export function resend(published, listings, screenshots, notes) {
  const wanted = listings.map(({ locale }) => locale).filter((locale) => screenshots[locale])
  const locales = addLocales(published, wanted)
  const texts = applyListings(
    locales.submission,
    listings.map((listing) =>
      locales.added.includes(listing.locale)
        ? { ...listing, fields: { ...listing.fields, releaseNotes: notes[listing.locale] ?? '' } }
        : listing,
    ),
  )
  const images = applyScreenshots(texts.submission, screenshots)
  return {
    submission: images.submission,
    entries: images.entries,
    log: [
      ...locales.added.map((locale) => `language added: ${locale}`),
      ...texts.skipped.map((line) => `listing skipped: ${line}`),
      ...images.skipped.map((locale) => `screenshots skipped: ${locale} is not a language of the listing`),
    ],
  }
}

/**
 * Each locale's *What's new* for `tag`: the lines added up to it, as they read
 * now, a translation corrected since included. None at all as soon as one of
 * the lines misses a language.
 */
function notesOf(tag) {
  try {
    const { listings } = listingsOf(tag.slice(1), tag)
    return Object.fromEntries(listings.map(({ locale, fields }) => [locale, fields.releaseNotes]))
  } catch (error) {
    console.log(`no What's new for a language added: ${error.message}`)
    return {}
  }
}

/** Writes `version`'s texts into the draft its package was just uploaded to. */
export async function writeRelease(api, version, { listings, news } = listingsOf(version)) {
  if (!news) return NO_NEWS
  const app = await api('GET')
  const pending = app[keyOf(app, 'pendingApplicationSubmission')]
  if (!pending) throw new Error('no submission is pending: the package was not uploaded')
  const draft = await api('GET', `/submissions/${pending.id}`)
  const { submission, skipped } = applyListings(draft, listings)
  for (const line of skipped) console.log(`listing skipped: ${line}`)
  await api('PUT', `/submissions/${pending.id}`, submission)
  console.log(`listings written into submission ${pending.id}`)
  return 0
}

async function main() {
  const [first, second, ...others] = process.argv.slice(2)
  const release = first === '--release'
  const tag = release ? `v${second}` : first
  if (!/^v\d+\.\d+\.\d+$/.test(tag ?? '') || (!release && second && second !== '--dry-run') || others.length > 0) {
    console.error('usage: node packaging/store/submit-listing.mjs <vX.Y.Z> [--dry-run] | --release <X.Y.Z>')
    process.exit(2)
  }
  const dryRun = second === '--dry-run'
  const env = process.env
  for (const name of ['TENANT_ID', 'CLIENT_ID', 'CLIENT_SECRET', 'PRODUCT_ID']) {
    if (!env[name]) throw new Error(`${name} is not set`)
  }

  if (release) {
    process.exitCode = await writeRelease(client(await token(env), env.PRODUCT_ID), second)
    return
  }

  // Lines added up to the tag: those merged since then belong to the next release.
  const notes = notesOf(tag)
  const listings = readListings()
  const screenshots = readScreenshots()
  const api = client(await token(env), env.PRODUCT_ID)

  const app = await api('GET')
  const pending = app[keyOf(app, 'pendingApplicationSubmission')]
  if (pending) {
    throw new Error(
      `submission ${pending.id} is already pending: finish or delete it in Partner Center, then run this again`,
    )
  }

  const created = await api('POST', '/submissions')
  const id = created.id
  console.log(`submission ${id} created from the last published one`)
  let committed = false
  try {
    const { submission, entries, log } = resend(created, listings, screenshots, notes)
    for (const line of log) console.log(line)
    await api('PUT', `/submissions/${id}`, submission)
    console.log(`listings written; ${entries.length} screenshots pending upload`)

    if (entries.length > 0) {
      const zip = storedZip(entries.map(({ name, path }) => ({ name, data: readFileSync(path) })))
      const upload = await fetch(created.fileUploadUrl, {
        method: 'PUT',
        headers: { 'x-ms-blob-type': 'BlockBlob', 'Content-Type': 'application/zip' },
        body: zip,
      })
      if (!upload.ok) throw new Error(`the screenshots' upload: HTTP ${upload.status} ${(await upload.text()).slice(0, 300)}`)
      console.log(`screenshots uploaded, ${zip.length} bytes`)
    }

    if (dryRun) {
      const read = await api('GET', `/submissions/${id}`)
      const byLanguage = read[keyOf(read, 'listings')] ?? {}
      for (const [locale, listing] of Object.entries(byLanguage)) {
        const base = listing[keyOf(listing, 'baseListing')] ?? {}
        const statuses = (base[keyOf(base, 'images')] ?? []).map((image) => image.fileStatus)
        console.log(`${locale}: images ${statuses.join(', ') || 'none'}`)
      }
      console.log('dry run: not committed')
      return
    }

    await api('POST', `/submissions/${id}/commit`)
    committed = true
    console.log('committed; waiting for Partner Center to take it')
    for (let i = 0; i < 40; i++) {
      await sleep(30_000)
      const status = await api('GET', `/submissions/${id}/status`)
      console.log(`status: ${status.status}`)
      if (/Failed$|^Canceled$/.test(status.status)) {
        throw new Error(`${status.status}: ${JSON.stringify(status.statusDetails ?? {}).slice(0, 1500)}`)
      }
      if (status.status !== 'CommitStarted') return
    }
    throw new Error('still committing after 20 minutes: see Partner Center')
  } finally {
    if (!committed) {
      await api('DELETE', `/submissions/${id}`).then(
        () => console.log(`submission ${id} deleted`),
        (error) => {
          // It would stop the next run: a green one must not hide it.
          process.exitCode = 1
          console.error(`submission ${id} could not be deleted, delete it in Partner Center: ${error.message}`)
        },
      )
    }
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message)
    process.exit(1)
  })
}

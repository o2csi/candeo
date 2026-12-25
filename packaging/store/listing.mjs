// Carries the Store listings kept in this folder into a Partner Center
// submission (#162), so what the Store shows is what was reviewed here. The
// *What's new* is not in the listings: each change users will see adds its line
// to `news/`, and a release gathers the lines added since the previous one (#220).
//
//   node packaging/store/listing.mjs <version>             what would be sent
//   node packaging/store/listing.mjs --preview [<version>] the release pull request's comment
//
// `submit-listing.mjs` sends it. Exit code 3 means no line was added since the
// previous release: Store users would be told nothing, and the submission must
// stay a draft until someone writes its What's new.
import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const NO_NEWS = 3

const HERE = dirname(fileURLToPath(import.meta.url))
const NEWS = 'news'
// Marks the release pull request's comment, so each merge edits it rather than adding one.
export const PREVIEW_MARKER = '<!-- store-news -->'

// Where a release's full notes are: the Store's *What's new* ends with a link to them.
const RELEASES = 'https://github.com/o2csi/candeo/releases/tag/'

/**
 * What frames the lines, by language: the version first, as Windows Terminal,
 * Files and DevToys start theirs, then where every change is, as Files,
 * PowerToys and EarTrumpet end theirs. Nobody writes the version by hand, so it
 * is never the previous one.
 */
const FRAME = {
  en: { version: 'Version {version}', all: 'All changes: {url}' },
  fr: { version: 'Version {version}', all: 'Tous les changements : {url}' },
  es: { version: 'Versión {version}', all: 'Todos los cambios: {url}' },
  de: { version: 'Version {version}', all: 'Alle Änderungen: {url}' },
  pt: { version: 'Versão {version}', all: 'Todas as mudanças: {url}' },
  zh: { version: '版本 {version}', all: '所有更改：{url}' },
  ja: { version: 'バージョン {version}', all: 'すべての変更点: {url}' },
}

// Partner Center's limits, checked here rather than discovered at certification.
const RELEASE_NOTES_MAX = 1500
const FEATURES_MAX = 20
const FEATURE_LENGTH_MAX = 200
const KEYWORDS_MAX = 7
const KEYWORD_LENGTH_MAX = 30

/**
 * One listing file: its locale and the four texts the submission carries. The
 * sections are read by position, not by title: the French file titles them in
 * French.
 */
export function parseListing(markdown) {
  const title = /^# .*\(([a-z]{2}-[A-Z]{2})\)\s*$/m.exec(markdown)
  if (!title) throw new Error('the title names no locale, as in "(en-US)"')

  const sections = markdown.split(/^## /m).slice(1)
  if (sections.length !== 4) {
    throw new Error(
      `4 sections expected (short description, description, features, search terms), found ${sections.length}`,
    )
  }
  const [shortDescription, description, features, keywords] = sections.map((section) =>
    section.slice(section.indexOf('\n') + 1).trim(),
  )

  // One feature per list item, as Partner Center shows them.
  const items = features
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => /^[-•]\s/.test(line))
    .map((line) => line.replace(/^[-•]\s+/, ''))
  if (items.length === 0) throw new Error('the features section lists nothing')
  if (items.length > FEATURES_MAX) throw new Error(`${items.length} features, the Store takes ${FEATURES_MAX}`)
  const longFeature = items.find((item) => item.length > FEATURE_LENGTH_MAX)
  if (longFeature) throw new Error(`feature "${longFeature}" is over ${FEATURE_LENGTH_MAX} characters`)

  const terms = keywords.split(',').map((term) => term.trim()).filter(Boolean)
  if (terms.length > KEYWORDS_MAX) throw new Error(`${terms.length} search terms, the Store takes ${KEYWORDS_MAX}`)
  const long = terms.find((term) => term.length > KEYWORD_LENGTH_MAX)
  if (long) throw new Error(`search term "${long}" is over ${KEYWORD_LENGTH_MAX} characters`)

  return {
    locale: title[1].toLowerCase(),
    fields: { shortDescription, description, features: items, keywords: terms },
  }
}

/** The language a fragment names a listing by: `en` for `en-us`. */
export function languageOf(listing) {
  return listing.locale.split('-')[0]
}

/** One fragment of `news/`: a line per language, `en: …`, nothing else. */
export function parseFragment(text, languages) {
  const lines = {}
  for (const line of text.split('\n').map((line) => line.trim()).filter(Boolean)) {
    const match = /^([a-z]{2}):\s*(.+)$/.exec(line)
    if (!match || !languages.includes(match[1])) {
      throw new Error(`"${line}" is not a line in ${languages.map((language) => `"${language}: …"`).join(' or ')}`)
    }
    if (lines[match[1]]) throw new Error(`two ${match[1]} lines`)
    lines[match[1]] = match[2]
  }
  const missing = languages.filter((language) => !lines[language])
  if (missing.length > 0) throw new Error(`no ${missing.join(', ')} line`)
  return lines
}

/**
 * Each language's *What's new*: a bullet per fragment, in the order of their
 * file names, which is how an author puts one change first. With `version`,
 * framed by that version and a link to its release.
 */
export function whatsNew(fragments, languages, version) {
  const parsed = Object.keys(fragments)
    .sort()
    .map((name) => {
      try {
        return parseFragment(fragments[name], languages)
      } catch (error) {
        throw new Error(`${name}: ${error.message}`)
      }
    })
  return Object.fromEntries(
    languages.map((language) => {
      const bullets = parsed.map((lines) => `• ${lines[language]}`).join('\n')
      const notes = version ? framed(bullets, language, version) : bullets
      if (notes.length > RELEASE_NOTES_MAX) {
        throw new Error(`the ${language} What's new holds ${notes.length} characters, the Store takes ${RELEASE_NOTES_MAX}`)
      }
      return [language, notes]
    }),
  )
}

function framed(bullets, language, version) {
  const frame = FRAME[language]
  if (!frame) throw new Error(`no What's new frame for ${language}`)
  const url = `${RELEASES}v${version}`
  return [frame.version.replace('{version}', version), bullets, frame.all.replace('{url}', url)].join('\n\n')
}

// The features a release pull request lists before it shortens the list.
const FEATURES_SHOWN = 20

/**
 * The release pull request's comment: the *What's new* as the release will send
 * it, then the features shipping against the listing. v0.22.0 shipped regions
 * with a listing that did not name them: the description and the screenshots are
 * only checked when someone thinks of it, so the comment asks where the merge is
 * decided. `listing` is `{ features, changed }`: the `feat` subjects since the
 * last release, and the listing files changed since then.
 */
export function previewComment(since, news, problem, listing) {
  const lines = [PREVIEW_MARKER, "### Microsoft Store: What's new", '']
  if (problem) {
    lines.push(`The lines added to \`packaging/store/news/\` since ${since} cannot be sent: ${problem}.`)
  } else if (!news) {
    lines.push(
      `No line added to \`packaging/store/news/\` since ${since}. Without one, the Store submission waits as a draft.`,
    )
  } else {
    lines.push(`Gathered from \`packaging/store/news/\` since ${since}, in every language written here: this release sends those the Store already lists.`)
    for (const [language, notes] of Object.entries(news)) lines.push('', `**${language}**`, '', notes)
  }
  if (listing && listing.features.length > 0) lines.push('', ...listingCheck(since, listing))
  return lines.join('\n')
}

function listingCheck(since, { features, changed }) {
  const lines = ['### Microsoft Store: listing and screenshots', '']
  if (changed.length === 0) {
    lines.push(
      `⚠️ ${features.length} feature${features.length > 1 ? 's' : ''} since ${since}, and the listings have not changed: check the description, the features and the screenshots before merging. The release sends \`packaging/store/listing-*.md\` as they are; the screenshots are changed in Partner Center by hand.`,
    )
  } else {
    lines.push(
      `Changed since ${since}: ${changed.map((path) => `\`${path}\``).join(', ')}. Check they name what ships, and the screenshots in Partner Center.`,
    )
  }
  lines.push('', ...features.slice(0, FEATURES_SHOWN).map((subject) => `- ${subject}`))
  if (features.length > FEATURES_SHOWN) lines.push(`- … and ${features.length - FEATURES_SHOWN} more`)
  return lines
}

/** The subjects of the `feat` commits between `since` and `ref`, oldest first. */
export function featuresSince(since, ref = 'HEAD', cwd = HERE) {
  const log = git(cwd, 'log', '--reverse', '--no-merges', '--format=%s', `${since}..${ref}`)
  return log
    .split('\n')
    .filter((subject) => /^feat(\([^)]*\))?!?:/.test(subject))
}

/** The listing files changed between `since` and `ref`, by path from `cwd`. */
export function listingsChanged(since, ref = 'HEAD', cwd = HERE) {
  return git(cwd, 'diff', '--relative', '--name-only', since, ref, '--', '.')
    .split('\n')
    .filter((path) => /^listing-.+\.md$/.test(path))
}

/** The key of `object` equal to `name` ignoring case: the API answers in camelCase, the CLI may not. */
function keyOf(object, name) {
  return Object.keys(object ?? {}).find((key) => key.toLowerCase() === name.toLowerCase())
}

/**
 * The submission with each listing's texts in place. Only fields the submission
 * already has are written — a field it lacks is one this kind of product does
 * not take, and adding it would be refused. What was skipped is returned, to
 * say so in the log.
 */
export function applyListings(submission, listings) {
  const updated = structuredClone(submission)
  const skipped = []
  const listingsKey = keyOf(updated, 'listings')
  if (!listingsKey) throw new Error('the submission has no listings')
  const byLocale = updated[listingsKey]

  for (const listing of listings) {
    const localeKey = keyOf(byLocale, listing.locale)
    if (!localeKey) {
      skipped.push(`${listing.locale}: not a language of this Store listing`)
      continue
    }
    const baseKey = keyOf(byLocale[localeKey], 'baseListing')
    if (!baseKey) {
      skipped.push(`${listing.locale}: no base listing`)
      continue
    }
    const base = byLocale[localeKey][baseKey]
    for (const [field, value] of Object.entries(listing.fields)) {
      const key = keyOf(base, field)
      if (key) base[key] = value
      else skipped.push(`${listing.locale}: no ${field} field`)
    }
  }
  return { submission: updated, skipped }
}

/** Every `listing-*.md` of this folder, parsed. */
export function readListings(folder = HERE) {
  return readdirSync(folder)
    .filter((name) => /^listing-.+\.md$/.test(name))
    .sort()
    .map((name) => {
      try {
        return parseListing(readFileSync(join(folder, name), 'utf8'))
      } catch (error) {
        throw new Error(`${name}: ${error.message}`)
      }
    })
}

function isFragment(path) {
  return /\.md$/.test(path) && !/(^|\/)README\.md$/.test(path)
}

/** Every fragment of `news/`, by path. */
export function readNews(folder = HERE) {
  return Object.fromEntries(
    readdirSync(join(folder, NEWS))
      .map((name) => `${NEWS}/${name}`)
      .filter(isFragment)
      .map((path) => [path, readFileSync(join(folder, path), 'utf8')]),
  )
}

function git(cwd, ...args) {
  return execFileSync('git', args, { cwd, encoding: 'utf8' }).trim()
}

/**
 * The release the *What's new* counts from: the last tag before `ref`, leaving
 * out `version`'s own tag, which the commit being released already carries.
 */
export function previousRelease(version, ref = 'HEAD', cwd = HERE) {
  const exclude = version ? ['--exclude', `v${version}`] : []
  return git(cwd, 'describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*', ...exclude, ref)
}

/**
 * The fragments added between `since` and `ref`, by path from `cwd`. Added only:
 * a fragment released and edited later stays with its release.
 */
export function newsAdded(since, ref = 'HEAD', cwd = HERE) {
  return git(cwd, 'diff', '--relative', '--name-only', '--no-renames', '--diff-filter=A', since, ref, '--', NEWS)
    .split('\n')
    .filter(isFragment)
}

/**
 * The listings with the *What's new* of `version`, from the lines added up to
 * `ref`; as they are when none was.
 */
export function listingsOf(version, ref = 'HEAD') {
  const listings = readListings()
  const added = newsAdded(previousRelease(version, ref), ref)
  if (added.length === 0) return { listings, news: false }
  const fragments = Object.fromEntries(added.map((path) => [path, readFileSync(join(HERE, path), 'utf8')]))
  const news = whatsNew(fragments, listings.map(languageOf), version)
  return {
    listings: listings.map((listing) => ({
      ...listing,
      fields: { ...listing.fields, releaseNotes: news[languageOf(listing)] },
    })),
    news: true,
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [first, second, ...others] = process.argv.slice(2)
  const preview = first === '--preview'
  // In a preview, the version the release pull request proposes, when its title
  // was read: the comment then shows exactly what will be sent.
  const version = preview ? second : first
  const isVersion = /^\d+\.\d+\.\d+$/.test(version ?? '')
  if ((preview ? version !== undefined && !isVersion : !isVersion || second) || others.length > 0) {
    console.error('usage: node packaging/store/listing.mjs <version> | --preview [<version>]')
    process.exit(2)
  }

  if (preview) {
    const languages = readListings().map(languageOf)
    const since = previousRelease()
    const added = newsAdded(since)
    const fragments = Object.fromEntries(added.map((path) => [path, readFileSync(join(HERE, path), 'utf8')]))
    const listing = { features: featuresSince(since), changed: listingsChanged(since) }
    let comment
    try {
      comment = previewComment(since, added.length > 0 ? whatsNew(fragments, languages, version) : null, null, listing)
    } catch (error) {
      comment = previewComment(since, null, error.message, listing)
    }
    console.log(comment)
    process.exit(0)
  }

  const { listings, news } = listingsOf(version)
  if (!news) {
    console.error(`No line added to packaging/store/news/ since ${previousRelease(version)}.`)
    process.exit(NO_NEWS)
  }
  console.log(JSON.stringify(listings, null, 2))
}

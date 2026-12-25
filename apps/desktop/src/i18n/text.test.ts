import { describe, expect, it, vi } from 'vitest'

import example from '@candeo/effects-api/src/example'

import { message } from '../api/journal'
import { i18n, joinNames, LANGUAGES, languageTag, showIn } from '.'
import { localized } from './text'

describe('message', () => {
  it('says a failure from Rust in the interface language, and in English for the log', () => {
    const failure = { code: 'effectNotFound', params: { name: 'Rain' } }
    showIn('fr')
    expect(message(failure)).toBe('Aucun effet nommé « Rain ».')
    expect(message(failure, 'en')).toBe('No effect is named “Rain”.')
    showIn('en')
    expect(message(new Error('boom'))).toBe('boom')
  })
})

describe('localized', () => {
  it('takes a plain string as it is', () => {
    expect(localized('Vitesse', 'en')).toBe('Vitesse')
  })

  it('takes the language asked, then English, then the first entry', () => {
    const text = { en: 'Speed', fr: 'Vitesse' }
    expect(localized(text, 'fr')).toBe('Vitesse')
    expect(localized(text, 'de')).toBe('Speed')
    expect(localized({ it: 'Velocità', es: 'Velocidad' }, 'de')).toBe('Velocità')
  })

  it('finds each language in the effect a new one starts from', () => {
    const texts = [example.description, ...Object.values(example.params ?? {}).map((p) => p.label)]
    expect(texts).toHaveLength(3)
    for (const text of texts) {
      expect(Object.keys(text as object).sort()).toEqual(['de', 'en', 'es', 'fr', 'ja', 'pt', 'zh'])
      for (const said of Object.values(text as object)) expect(said).not.toBe('')
    }
  })

  it('is empty when there is nothing to say', () => {
    expect(localized(undefined)).toBe('')
    expect(localized({}, 'fr')).toBe('')
  })

  it('uses the interface language by default', () => {
    showIn('fr')
    expect(localized({ en: 'Speed', fr: 'Vitesse' })).toBe('Vitesse')
    showIn('en')
    expect(localized({ en: 'Speed', fr: 'Vitesse' })).toBe('Speed')
  })
})

describe('the language shown', () => {
  it('is said to the page and to dates as a tag: which Portuguese, which Chinese writing', () => {
    const page = { lang: '' }
    vi.stubGlobal('document', { documentElement: page })
    const said = LANGUAGES.map((language) => {
      showIn(language)
      return [language, page.lang, languageTag()]
    })
    vi.unstubAllGlobals()
    showIn('en')
    expect(said).toEqual([
      ['en', 'en', 'en'],
      ['fr', 'fr', 'fr'],
      ['es', 'es', 'es'],
      ['de', 'de', 'de'],
      ['pt', 'pt-BR', 'pt-BR'],
      ['zh', 'zh-Hans', 'zh-Hans'],
      ['ja', 'ja', 'ja'],
    ])
  })

  it('separates names its own way', () => {
    const said = LANGUAGES.map((language) => {
      showIn(language)
      return joinNames(['A', 'B', 'C'])
    })
    showIn('en')
    expect(said).toEqual(['A, B, C', 'A, B, C', 'A, B, C', 'A, B, C', 'A, B, C', 'A、B、C', 'A、B、C'])
  })
})

describe('catalogs', () => {
  /** Every text of a catalog by its path, `a.b.c`. */
  function texts(catalog: object, prefix = ''): [string, string][] {
    return Object.entries(catalog).flatMap(([k, v]): [string, string][] =>
      typeof v === 'string' ? [[`${prefix}${k}`, v]] : texts(v, `${prefix}${k}.`),
    )
  }

  const catalogs = i18n.global.messages.value
  const english = new Map(texts(catalogs.en))
  const others = LANGUAGES.filter((l) => l !== 'en')

  const forms = (text: string) => text.split('|')
  const placeholders = (text: string) =>
    [...new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort()

  it('are those of the languages offered, each named in itself', () => {
    expect(LANGUAGES).toEqual(['en', 'fr', 'es', 'de', 'pt', 'zh', 'ja'])
    for (const language of LANGUAGES)
      expect(catalogs[language].settings.language.names).toEqual({
        en: 'English',
        fr: 'Français',
        es: 'Español',
        de: 'Deutsch',
        pt: 'Português (Brasil)',
        zh: '简体中文',
        ja: '日本語',
      })
  })

  /** `vue-tsc` checks each against the English shape; this also catches extra keys. */
  it('say the same things in every language', () => {
    expect(english.size).toBeGreaterThan(800)
    for (const language of others)
      expect(
        texts(catalogs[language])
          .map(([key]) => key)
          .sort(),
        language,
      ).toEqual([...english.keys()].sort())
  })

  it('leave nothing empty', () => {
    const empty = LANGUAGES.flatMap((language) =>
      texts(catalogs[language])
        .filter(([, text]) => forms(text).some((form) => form.trim() === ''))
        .map(([key]) => `${language} ${key}`),
    )
    expect(empty).toEqual([])
  })

  /** One form serves every count: it holds what any of the English ones holds. */
  it('fill in what the English text fills in, form by form', () => {
    const differing = others.flatMap((language) =>
      texts(catalogs[language])
        .filter(([key, text]) => {
          const model = forms(english.get(key) ?? '')
          const own = forms(text)
          return own.some((form, i) => {
            const like = own.length === model.length ? model[i] : model.join()
            return placeholders(form).join() !== placeholders(like).join()
          })
        })
        .map(([key]) => `${language} ${key}`),
    )
    expect(differing).toEqual([])
  })

  /**
   * Two forms are one and many, three add none: another number of them would
   * give a count the wrong one. This key alone adds *none* where English has a
   * single form.
   */
  it('have the plural forms of the English text, or a single one', () => {
    const addsNone = 'devices.summary.unreachable'
    const differing = LANGUAGES.flatMap((language) =>
      texts(catalogs[language])
        .filter(([key, text]) => {
          const count = forms(text).length
          const allowed = key === addsNone ? [1, 3] : [1, forms(english.get(key) ?? '').length]
          return !allowed.includes(count)
        })
        .map(([key]) => `${language} ${key}`),
    )
    expect(differing).toEqual([])
  })

  /**
   * Rust fills the same texts knowing `{name}` and `|` alone (`i18n.rs`):
   * vue-i18n's other syntax, `@` first, would be read by the window and shown
   * as it is by the tray.
   */
  it('read in the window with no syntax but names and forms', () => {
    const differing: string[] = []
    for (const language of LANGUAGES) {
      showIn(language)
      for (const [key, text] of texts(catalogs[language])) {
        const named = Object.fromEntries(placeholders(text).map((p) => [p, `<${p}>`]))
        const own = forms(text)
        own.forEach((form, i) => {
          const count = own.length === 2 ? i + 1 : i
          const plain = (own.length > 1 ? form.trim() : form).replace(/\{(\w+)\}/g, '<$1>')
          const said = (i18n.global.t as (k: string, n: object, c: number) => string)(key, named, count)
          if (said !== plain) differing.push(`${language} ${key}: ${said}`)
        })
      }
    }
    showIn('en')
    expect(differing).toEqual([])
  })
})

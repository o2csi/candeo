import { BLACK, defineEffect, mix } from '@candeo/effects-api'

// What Dota 2 says of your hero, once connected in the Games tab
// (`docs/design/game-state-integration.md`): health on the number keys, mana on
// the function keys, the day or the night under them, a stun flickering yellow,
// smoke dimming everything, and the keyboard breathing red while you wait to
// respawn. Before the game says anything, both bars glow faintly: waiting, not
// broken.

const HEALTH_FULL = { r: 32, g: 200, b: 64 }
const HEALTH_LOW = { r: 235, g: 24, b: 24 }
const MANA = { r: 40, g: 110, b: 255 }
const DAY = { r: 60, g: 36, b: 8 }
const NIGHT = { r: 10, g: 14, b: 48 }
const STUN = { r: 255, g: 210, b: 40 }
const DEAD = { r: 180, g: 0, b: 0 }
const SMOKE = { r: 70, g: 40, b: 110 }

export default defineEffect({
  description: {
    en: 'Your hero in Dota 2 — health, mana, day and night, stuns — once connected in Games',
    fr: 'Votre héros dans Dota 2 — vie, mana, jour et nuit, étourdissements — une fois connecté dans Jeux',
    es: 'Tu héroe en Dota 2 (vida, maná, día y noche, aturdimientos), una vez conectado en Juegos',
    de: 'Ihr Held in Dota 2 (Gesundheit, Mana, Tag und Nacht, Betäubungen), sobald unter Spiele verbunden',
    pt: 'Seu herói no Dota 2 (vida, mana, dia e noite, atordoamentos), depois de conectado em Jogos',
    zh: '显示《Dota 2》英雄的生命值、魔法值、昼夜和眩晕，需先在“游戏”中连接',
    ja: 'Dota 2 のヒーローの体力、マナ、昼夜、スタンを表示（「ゲーム」で接続後）',
  },
  kinds: 'all',
  requires: ['matrix'],
  inputs: ['signals'],
  game: 'dota2',
  params: {
    healthFull: {
      kind: 'color',
      label: {
        en: 'Full health',
        fr: 'Vie pleine',
        es: 'Vida completa',
        de: 'Volle Gesundheit',
        pt: 'Vida cheia',
        zh: '满生命值',
        ja: '体力満タン',
      },
      default: HEALTH_FULL,
    },
    healthLow: {
      kind: 'color',
      label: {
        en: 'Low health',
        fr: 'Vie basse',
        es: 'Vida baja',
        de: 'Wenig Gesundheit',
        pt: 'Vida baixa',
        zh: '低生命值',
        ja: '体力わずか',
      },
      default: HEALTH_LOW,
    },
    mana: {
      kind: 'color',
      label: { en: 'Mana', fr: 'Mana', es: 'Maná', de: 'Mana', pt: 'Mana', zh: '魔法值', ja: 'マナ' },
      default: MANA,
    },
    day: {
      kind: 'color',
      label: { en: 'Day', fr: 'Jour', es: 'Día', de: 'Tag', pt: 'Dia', zh: '白天', ja: '昼' },
      default: DAY,
    },
    night: {
      kind: 'color',
      label: { en: 'Night', fr: 'Nuit', es: 'Noche', de: 'Nacht', pt: 'Noite', zh: '夜晚', ja: '夜' },
      default: NIGHT,
    },
    stun: {
      kind: 'color',
      label: { en: 'Stunned', fr: 'Étourdi', es: 'Aturdido', de: 'Betäubt', pt: 'Atordoado', zh: '眩晕', ja: 'スタン中' },
      default: STUN,
    },
    dead: {
      kind: 'color',
      label: {
        en: 'Waiting to respawn',
        fr: 'En attente de réapparition',
        es: 'Esperando reaparecer',
        de: 'Wartet auf Wiederbelebung',
        pt: 'Esperando renascer',
        zh: '等待复活',
        ja: '復活待ち',
      },
      default: DEAD,
    },
  },
  render({ layout, signals, time, frame, params }) {
    if (layout.keys.length === 0) return
    const level = (name = '') => {
      const value = signals[name]
      return typeof value === 'number' ? Math.min(100, Math.max(0, value)) / 100 : null
    }
    const health = level('dota2.health')
    const mana = level('dota2.mana')
    const dead = signals['dota2.respawn'] !== undefined && signals['dota2.respawn'] !== ''
    const stunned = signals['dota2.stunned'] === 'yes'
    const smoked = signals['dota2.smoked'] === 'yes'
    const daytime = signals['dota2.daytime']

    const full = params.healthFull ?? HEALTH_FULL
    const low = params.healthLow ?? HEALTH_LOW
    const ground = daytime === 'day' ? (params.day ?? DAY) : daytime === 'night' ? (params.night ?? NIGHT) : BLACK

    // The keys highest on the keyboard carry the bars: the function keys, then
    // the numbers under them. By where they sit, not by how the board is wired:
    // some keyboards put keys of one line on several wiring rows.
    const lines = new Map()
    let top = -Infinity
    for (const key of [...layout.keys].sort((a, b) => (a.y ?? a.row) - (b.y ?? b.row))) {
      const y = key.y ?? key.row
      if (y - top >= (key.h ?? 1) / 2) {
        top = y
        lines.set(lines.size, [])
      }
      lines.get(lines.size - 1).push(key)
    }
    const bars = [
      { level: mana, colour: params.mana ?? MANA },
      { level: health, colour: health === null ? full : mix(low, full, health) },
    ]
    const lit = new Map()
    bars.forEach((bar, i) => {
      const keys = [...(lines.get(i) ?? [])].sort((a, b) => (a.x ?? a.col) - (b.x ?? b.col))
      keys.forEach((key, at) => {
        const on = bar.level !== null && (at + 1) / keys.length <= bar.level
        lit.set(key.index, on ? bar.colour : mix(ground, bar.colour, 0.08))
      })
    })

    const breath = 0.2 + 0.5 * (0.5 + 0.5 * Math.sin(time * Math.PI))
    const flicker = 0.5 + 0.5 * Math.sin(time * Math.PI * 12)
    for (const key of layout.keys) {
      let colour = ground
      if (dead) {
        colour = mix(BLACK, params.dead ?? DEAD, breath)
      } else {
        colour = lit.get(key.index) ?? ground
        if (stunned) colour = mix(colour, params.stun ?? STUN, 0.3 + 0.4 * flicker)
      }
      if (smoked) colour = mix(colour, SMOKE, 0.5)
      frame.set(key, colour)
    }
  },
})

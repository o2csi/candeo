// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 859b9f059ea16faf2191b4ff5b17c4b6eb95b8e57ff9fb53e48f6af662657c59
// Status row — one key per signal along the top row, lit by what it says.
//
// A dashboard for what other programs report: `build` is `failed`, `deploy` is
// `ok`, `tests` are `running`, `agent` is `waiting` for you. Each signal takes a
// key of the top row, left to right in the alphabetical order of its name,
// whatever order the signals arrive in; the key's colour says how it is going. Signals beyond
// the row's length are not shown. A prefix keeps only the names that start
// with it — `ci.` for `ci.build` and `ci.tests` — when other signals are held
// for other things.
//
// It reads every signal held (`inputs: ['signals']`) — the case the bag is for:
// many values at once, without knowing how many. With none, which is how the
// swatch is sampled, the row breathes dimly, waiting.
import { defineEffect, mix } from '@candeo/effects-api';
const GOOD = { r: 32, g: 200, b: 64 };
const BUSY = { r: 255, g: 150, b: 0 };
const BAD = { r: 235, g: 24, b: 24 };
const WAITS = { r: 40, g: 120, b: 255 };
const OTHER = { r: 150, g: 150, b: 165 };
const IDLE = { r: 36, g: 44, b: 60 };
const BLACK = { r: 0, g: 0, b: 0 };
/** Words senders commonly use, lower case. Anything else is shown as other. */
const GOOD_WORDS = new Set([
    'ok', 'success', 'succeeded', 'passed', 'pass', 'green', 'up', 'on', 'done', 'true', 'healthy',
]);
const BUSY_WORDS = new Set([
    'running', 'pending', 'busy', 'building', 'queued', 'progress', 'in_progress', 'in-progress',
    'starting', 'warning', 'warn', 'yellow',
]);
const BAD_WORDS = new Set([
    'failed', 'failure', 'fail', 'error', 'errored', 'broken', 'down', 'red', 'critical', 'false', 'ko',
]);
/** How a word reads: `good`, `busy`, `waits`, `bad`, or `other` when it is none of those. */
function kindOf(word = '') {
    const w = word.trim().toLowerCase();
    if (GOOD_WORDS.has(w))
        return 'good';
    if (BUSY_WORDS.has(w))
        return 'busy';
    if (BAD_WORDS.has(w))
        return 'bad';
    if (w === 'waiting')
        return 'waits';
    return 'other';
}
/** A number as a level from 0, fine, to 1 — or 100 — the worst. */
function levelOf(value = 0) {
    const level = value <= 1 ? value : value / 100;
    return Math.min(1, Math.max(0, level));
}
export default defineEffect({
    description: {
        en: 'One key of the top row per signal received, green, amber, blue or red by what it says',
        fr: 'Une touche de la rangée du haut par signal reçu, verte, ambre, bleue ou rouge selon ce qu’il dit',
        es: 'Una tecla de la fila superior por señal recibida, verde, ámbar, azul o roja según lo que diga',
        de: 'Eine Taste der obersten Reihe pro empfangenem Signal, je nach Inhalt grün, gelb, blau oder rot',
        pt: 'Uma tecla da fileira superior por sinal recebido, verde, âmbar, azul ou vermelha conforme o que diz',
        zh: '顶行每个按键对应一个收到的信号，按内容显示绿色、琥珀色、蓝色或红色',
        ja: '受信したシグナルごとに最上段のキー 1 つが、内容に応じて緑、黄、青、赤に光る',
    },
    kinds: 'all',
    requires: ['matrix'],
    inputs: ['signals'],
    params: {
        good: {
            kind: 'color',
            label: {
                en: 'Going well',
                fr: 'Tout va bien',
                es: 'Todo va bien',
                de: 'Alles gut',
                pt: 'Tudo bem',
                zh: '一切正常',
                ja: '順調',
            },
            default: GOOD,
        },
        busy: {
            kind: 'color',
            label: {
                en: 'Under way',
                fr: 'En cours',
                es: 'En curso',
                de: 'In Arbeit',
                pt: 'Em andamento',
                zh: '进行中',
                ja: '進行中',
            },
            default: BUSY,
        },
        waits: {
            kind: 'color',
            label: {
                en: 'Waiting for you',
                fr: 'En attente de vous',
                es: 'Te está esperando',
                de: 'Wartet auf Sie',
                pt: 'Esperando você',
                zh: '等待你处理',
                ja: 'あなたの対応待ち',
            },
            default: WAITS,
        },
        bad: {
            kind: 'color',
            label: {
                en: 'Something wrong',
                fr: 'Problème',
                es: 'Problema',
                de: 'Problem',
                pt: 'Problema',
                zh: '出现问题',
                ja: '問題あり',
            },
            default: BAD,
        },
        pulse: {
            kind: 'boolean',
            label: {
                en: 'Pulse what is under way',
                fr: 'Faire pulser ce qui est en cours',
                es: 'Hacer latir lo que está en curso',
                de: 'Laufendes pulsieren lassen',
                pt: 'Pulsar o que está em andamento',
                zh: '进行中的项目脉动',
                ja: '進行中のものを脈打たせる',
            },
            default: true,
        },
        prefix: {
            kind: 'text',
            label: {
                en: 'Only the names starting with',
                fr: 'Seulement les noms commençant par',
                es: 'Solo los nombres que empiecen por',
                de: 'Nur Namen, die beginnen mit',
                pt: 'Somente os nomes que começam com',
                zh: '仅限以此开头的名称',
                ja: '次の文字で始まる名前のみ',
            },
            default: '',
        },
    },
    render({ layout, time, signals, frame, params }) {
        if (layout.keys.length === 0)
            return;
        const good = params.good ?? GOOD;
        const busy = params.busy ?? BUSY;
        const waits = params.waits ?? WAITS;
        const bad = params.bad ?? BAD;
        // The top row, left to right: function keys on a keyboard, the zones of a
        // device that has only zones.
        const top = Math.min(...layout.keys.map((key) => key.row));
        const row = layout.keys.filter((key) => key.row === top).sort((a, b) => a.col - b.col);
        const prefix = params.prefix ?? '';
        const names = Object.keys(signals)
            .filter((name) => name.startsWith(prefix))
            .sort();
        if (names.length === 0) {
            const breath = 0.5 + 0.5 * Math.sin(time * 1.5);
            for (const key of row)
                frame.set(key, mix(BLACK, IDLE, 0.4 + 0.6 * breath));
            return;
        }
        // Once a second, so a busy key reads as busy rather than as a fault.
        const beat = (params.pulse ?? true) ? 0.55 + 0.45 * Math.sin(time * Math.PI * 2) : 1;
        row.forEach((key, i) => {
            const name = names[i];
            if (name === undefined)
                return;
            const value = signals[name];
            if (typeof value === 'number') {
                frame.set(key, mix(good, bad, levelOf(value)));
                return;
            }
            const kind = typeof value === 'boolean' ? (value ? 'good' : 'bad') : kindOf(String(value));
            if (kind === 'good')
                frame.set(key, good);
            else if (kind === 'bad')
                frame.set(key, bad);
            else if (kind === 'waits')
                frame.set(key, waits);
            else if (kind === 'busy')
                frame.set(key, mix(BLACK, busy, beat));
            else
                frame.set(key, OTHER);
        });
    },
});

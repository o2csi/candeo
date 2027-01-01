// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: c01da34faf26fa97b8b52250da0fc23561e4b0ca49f2b97f5e3ce3ccb35285c0
// Beat pulse — the whole keyboard flashes on each beat of the sound playing,
// and glows with its level in between.
//
// A beat is a sudden jump in the low bands (`inputs: ['audio']`), where a kick
// drum lands, as sensitive as Settings › Sound says. The flash fades over the
// chosen time; between beats the keys keep a glow that follows the
// level, so quiet passages are not dark. The colour can turn a step around the
// colour wheel at each beat.
//
// With nothing playing, which is also how the swatch is sampled, the keyboard
// keeps the colour dimly.
import { defineEffect, hsv, mix } from '@candeo/effects-api';
const COLOR = { r: 255, g: 60, b: 180 };
const BLACK = { r: 0, g: 0, b: 0 };
/** How much of the colour stays lit at rest, and how much the level adds. */
const REST = 0.08;
const GLOW = 0.35;
// The last beat and the colour it turned to, kept from one frame to the next.
let lastBeat = -Infinity;
let turns = 0;
/** The colour's hue, in degrees, to turn it around the wheel. */
function hueOf(c = BLACK) {
    const max = Math.max(c.r, c.g, c.b);
    const min = Math.min(c.r, c.g, c.b);
    if (max === min)
        return 0;
    const d = max - min;
    const h = max === c.r ? ((c.g - c.b) / d) % 6 : max === c.g ? (c.b - c.r) / d + 2 : (c.r - c.g) / d + 4;
    return h * 60;
}
export default defineEffect({
    description: {
        en: 'The whole keyboard flashing on each beat, glowing with the sound in between',
        fr: 'Tout le clavier qui s’illumine à chaque temps fort, et luit avec le son entre deux',
        es: 'Todo el teclado destella en cada golpe y brilla con el sonido entre uno y otro',
        de: 'Die ganze Tastatur blitzt bei jedem Beat und glüht dazwischen mit dem Ton',
        pt: 'O teclado inteiro pisca a cada batida e brilha com o som entre elas',
        zh: '整个键盘随节拍闪亮，间隙中随声音发光',
        ja: 'ビートごとにキーボード全体が光り、合間は音に合わせてほのかに輝く',
    },
    kinds: 'all',
    inputs: ['audio'],
    params: {
        color: {
            kind: 'color',
            label: { en: 'Colour', fr: 'Couleur', es: 'Color', de: 'Farbe', pt: 'Cor', zh: '颜色', ja: '色' },
            default: COLOR,
        },
        fade: {
            kind: 'number',
            label: {
                en: 'Flash length (s)',
                fr: 'Durée du flash (s)',
                es: 'Duración del destello (s)',
                de: 'Dauer des Blitzes (s)',
                pt: 'Duração do clarão (s)',
                zh: '闪光时长（秒）',
                ja: '光る長さ（秒）',
            },
            min: 0.05,
            max: 1,
            step: 0.05,
            default: 0.3,
        },
        turn: {
            kind: 'boolean',
            label: {
                en: 'Change colour on each beat',
                fr: 'Changer de couleur à chaque temps',
                es: 'Cambiar de color en cada golpe',
                de: 'Farbe bei jedem Beat wechseln',
                pt: 'Mudar de cor a cada batida',
                zh: '每个节拍更换颜色',
                ja: 'ビートごとに色を変える',
            },
            default: true,
        },
    },
    render({ layout, time, audio, frame, params }) {
        const base = params.color ?? COLOR;
        const fade = Math.max(0.01, Number(params.fade ?? 0.3));
        // A time before the last beat is a restart: the preview starts from zero.
        if (time < lastBeat)
            lastBeat = -Infinity;
        if (audio.beat) {
            lastBeat = time;
            turns += 1;
        }
        const color = (params.turn ?? true) ? hsv(hueOf(base) + turns * 47, 1, 1) : base;
        const flash = Math.exp(-(time - lastBeat) / fade);
        const glow = REST + GLOW * audio.level;
        const lit = mix(BLACK, color, Math.min(1, Math.max(flash, glow)));
        for (const key of layout.keys)
            frame.set(key, lit);
    },
});

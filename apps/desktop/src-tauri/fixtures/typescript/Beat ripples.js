// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 8d5cad6e10e4a2e56806a85563b7c2028015c46096669f6776c9a70331bed220
// Beat ripples — each beat of the sound playing sends a ring out from the middle
// of the keyboard.
//
// Ripples, beaten by the music (`inputs: ['audio']`): a beat, a sudden jump in
// the low bands, starts a ring at the keyboard's physical centre, and it
// spreads and fades. Its colour can follow the sound: red when the music sits low, blue
// when it sits high, from where its energy is across the bands at that beat.
//
// With nothing playing, which is also how the swatch is sampled, only the
// background shows.
import { bounds, center, defineEffect, hsv, mix } from '@candeo/effects-api';
const COLOR = { r: 80, g: 200, b: 255 };
const BACKGROUND = { r: 4, g: 6, b: 16 };
/** A ring's thickness, in keys. */
const WIDTH = 1.4;
/** More rings than this at once is a blur, not ripples. */
const MOST = 8;
// The rings under way: when each started, and its colour.
let rings = [{ start: -Infinity, color: COLOR }];
/** Where the sound sits, 0 all low to 1 all high: its energy's centre across the bands. */
function toneOf(bands = [0]) {
    const total = bands.reduce((sum, b) => sum + b, 0);
    if (total === 0)
        return 0.5;
    return bands.reduce((sum, b, i) => sum + b * i, 0) / total / (bands.length - 1);
}
export default defineEffect({
    description: {
        en: 'A ring spreading from the middle of the keyboard on each beat of the sound',
        fr: 'Un anneau qui part du centre du clavier à chaque temps fort du son',
        es: 'Un anillo que se expande desde el centro del teclado en cada golpe del sonido',
        de: 'Ein Ring, der sich bei jedem Beat von der Mitte der Tastatur ausbreitet',
        pt: 'Um anel que se expande do centro do teclado a cada batida do som',
        zh: '每个节拍都有一道光环从键盘中央扩散',
        ja: 'ビートごとにキーボードの中央から輪が広がる',
    },
    kinds: 'all',
    requires: ['geometry'],
    inputs: ['audio'],
    params: {
        color: {
            kind: 'color',
            label: { en: 'Colour', fr: 'Couleur', es: 'Color', de: 'Farbe', pt: 'Cor', zh: '颜色', ja: '色' },
            default: COLOR,
        },
        follow: {
            kind: 'boolean',
            label: {
                en: 'Colour by the sound, low red to high blue',
                fr: 'Couleur selon le son, grave rouge à aigu bleu',
                es: 'Color según el sonido, de grave rojo a agudo azul',
                de: 'Farbe nach dem Ton, tief rot bis hoch blau',
                pt: 'Cor conforme o som, do grave vermelho ao agudo azul',
                zh: '颜色随声音变化，低音为红，高音为蓝',
                ja: '音の高さで色を変える（低音は赤、高音は青）',
            },
            default: true,
        },
        background: {
            kind: 'color',
            label: { en: 'Background', fr: 'Fond', es: 'Fondo', de: 'Hintergrund', pt: 'Fundo', zh: '背景', ja: '背景' },
            default: BACKGROUND,
        },
        speed: {
            kind: 'number',
            label: {
                en: 'Speed (keys per second)',
                fr: 'Vitesse (touches par seconde)',
                es: 'Velocidad (teclas por segundo)',
                de: 'Geschwindigkeit (Tasten pro Sekunde)',
                pt: 'Velocidade (teclas por segundo)',
                zh: '速度（按键/秒）',
                ja: '速さ（キー/秒）',
            },
            min: 5,
            max: 40,
            step: 1,
            default: 18,
        },
    },
    render({ layout, time, audio, frame, params }) {
        if (layout.keys.length === 0)
            return;
        const background = params.background ?? BACKGROUND;
        const speed = Number(params.speed ?? 18);
        const area = bounds(layout);
        const cx = area.x + area.w / 2;
        const cy = area.y + area.h / 2;
        // A ring is gone once it has crossed the keyboard.
        const life = Math.hypot(area.w, area.h) / 2 / speed + 0.2;
        // A time before the last ring is a restart: the preview starts from zero.
        if (rings.some((ring) => ring.start > time))
            rings = [];
        if (audio.beat) {
            const tone = toneOf([...audio.bands]);
            const color = (params.follow ?? true) ? hsv(240 * tone, 1, 1) : (params.color ?? COLOR);
            rings.push({ start: time, color });
        }
        rings = rings.filter((ring) => time - ring.start < life).slice(-MOST);
        for (const key of layout.keys) {
            const c = center(key);
            const d = Math.hypot(c.x - cx, c.y - cy);
            let color = background;
            for (const ring of rings) {
                const age = time - ring.start;
                const near = 1 - Math.abs(d - age * speed) / WIDTH;
                if (near > 0)
                    color = mix(color, ring.color, near * (1 - age / life));
            }
            frame.set(key, color);
        }
    },
});

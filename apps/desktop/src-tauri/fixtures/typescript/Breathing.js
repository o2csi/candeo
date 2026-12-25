// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: eccf4e21c6db40995e3d68a3fc0a27af09c37be25ddf695a437b52c11d812e6a
// Breathing — a single color whose intensity swells and falls.
//
// No variation in space: the whole keyboard breathes together. It is the
// counterexample to the waves, and the demonstration that one color parameter is
// enough to make an effect.
import { defineEffect, rgb } from '@candeo/effects-api';
const DEFAULT_COLOR = { r: 255, g: 96, b: 0 };
export default defineEffect({
    description: {
        en: 'The whole keyboard breathes, in a single color',
        fr: "Tout le clavier respire, d'une seule couleur",
        es: 'Todo el teclado respira, en un solo color',
        de: 'Die ganze Tastatur atmet in einer einzigen Farbe',
        pt: 'O teclado inteiro respira, em uma só cor',
        zh: '整个键盘以单一颜色呼吸',
        ja: 'キーボード全体が 1 色で呼吸する',
    },
    kinds: 'all',
    params: {
        color: {
            kind: 'color',
            label: { en: 'Color', fr: 'Couleur', es: 'Color', de: 'Farbe', pt: 'Cor', zh: '颜色', ja: '色' },
            default: DEFAULT_COLOR,
        },
        period: {
            kind: 'number',
            label: {
                en: 'Period (s)',
                fr: 'Période (s)',
                es: 'Periodo (s)',
                de: 'Dauer eines Zyklus (s)',
                pt: 'Período (s)',
                zh: '周期（秒）',
                ja: '周期（秒）',
            },
            min: 1,
            max: 20,
            step: 0.5,
            default: 5,
        },
    },
    render({ layout, time, frame, params }) {
        const color = params.color ?? DEFAULT_COLOR;
        const period = Number(params.period ?? 5);
        // A sine, not an inverted cosine: the effect starts at half intensity rather
        // than black. An effect whose first frame is black looks like an effect that
        // did not start.
        const k = 0.5 + 0.5 * Math.sin((2 * Math.PI * time) / period);
        for (const key of layout.keys) {
            frame.set(key, rgb(color.r * k, color.g * k, color.b * k));
        }
    },
});

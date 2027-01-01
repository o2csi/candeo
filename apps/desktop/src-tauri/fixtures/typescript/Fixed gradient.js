// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: f345cf9df2c3aab2e0f724154727bb1e25b134d1ff863442385f615a020563b1
// Fixed gradient — two colors, and nothing moves.
//
// Its `render` does not use `time`: an effect does not have to be an animation.
// It is also the one kept on while working.
//
// It interpolates over the **matrix column**, and was reviewed when "Radial wave"
// moved to physical distances without being changed. What a gradient promises is
// an order — "this color on one side, that one on the other" — not a distance,
// and the order of the columns is the order of the keys. What shifts by a few
// tenths is the bottom row, where three wide keys share four columns; it shows
// when looked for, and making it exact would demand the geometry for an effect
// that does not need it.
import { defineEffect, mix } from '@candeo/effects-api';
const DEFAULT_FROM = { r: 255, g: 0, b: 128 };
const DEFAULT_TO = { r: 0, g: 128, b: 255 };
export default defineEffect({
    description: {
        en: 'A motionless gradient between two colors',
        fr: 'Un dégradé entre deux couleurs, immobile',
        es: 'Un degradado fijo entre dos colores',
        de: 'Ein unbewegter Verlauf zwischen zwei Farben',
        pt: 'Um gradiente imóvel entre duas cores',
        zh: '两种颜色之间的静止渐变',
        ja: '2 色間の動かないグラデーション',
    },
    kinds: 'all',
    requires: ['matrix'],
    params: {
        from: {
            kind: 'color',
            label: {
                en: 'Start color',
                fr: 'Couleur de départ',
                es: 'Color inicial',
                de: 'Startfarbe',
                pt: 'Cor inicial',
                zh: '起始颜色',
                ja: '開始色',
            },
            default: DEFAULT_FROM,
        },
        to: {
            kind: 'color',
            label: {
                en: 'End color',
                fr: "Couleur d'arrivée",
                es: 'Color final',
                de: 'Endfarbe',
                pt: 'Cor final',
                zh: '结束颜色',
                ja: '終了色',
            },
            default: DEFAULT_TO,
        },
        axis: {
            kind: 'choice',
            label: { en: 'Direction', fr: 'Sens', es: 'Dirección', de: 'Richtung', pt: 'Direção', zh: '方向', ja: '方向' },
            options: [
                {
                    value: 'horizontal',
                    label: {
                        en: 'Horizontal',
                        fr: 'Horizontal',
                        es: 'Horizontal',
                        de: 'Waagerecht',
                        pt: 'Horizontal',
                        zh: '水平',
                        ja: '横',
                    },
                },
                {
                    value: 'vertical',
                    label: { en: 'Vertical', fr: 'Vertical', es: 'Vertical', de: 'Senkrecht', pt: 'Vertical', zh: '垂直', ja: '縦' },
                },
            ],
            default: 'horizontal',
        },
    },
    render({ layout, frame, params }) {
        const from = params.from ?? DEFAULT_FROM;
        const to = params.to ?? DEFAULT_TO;
        const vertical = params.axis === 'vertical';
        const span = vertical ? layout.rows - 1 : layout.cols - 1;
        for (const key of layout.keys) {
            frame.set(key, mix(from, to, (vertical ? key.row : key.col) / span));
        }
    },
});

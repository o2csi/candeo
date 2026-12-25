// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: e8d4d0228e153e4c58f844b0954340b8a980274f902d51cf7c2c02fc63d0033e
// Color wheel — every hue at once, arranged by angle around the center of the
// keyboard, turning.
//
// The angle is measured on the physical drawing, not on the matrix: on a
// keyboard four times wider than it is tall, a matrix angle would squeeze the
// whole wheel into a few columns at each end.
import { bounds, center, defineEffect, hsv } from '@candeo/effects-api';
export default defineEffect({
    description: {
        en: 'Every hue around the center of the keyboard, turning',
        fr: 'Toutes les teintes autour du centre du clavier, qui tournent',
        es: 'Todos los tonos girando alrededor del centro del teclado',
        de: 'Alle Farbtöne, die sich um die Mitte der Tastatur drehen',
        pt: 'Todos os matizes girando em torno do centro do teclado',
        zh: '所有色相围绕键盘中心旋转',
        ja: 'すべての色相がキーボードの中心を回る',
    },
    kinds: 'all',
    requires: ['geometry'],
    params: {
        speed: {
            kind: 'number',
            label: {
                en: 'Speed (°/s)',
                fr: 'Vitesse (°/s)',
                es: 'Velocidad (°/s)',
                de: 'Geschwindigkeit (°/s)',
                pt: 'Velocidade (°/s)',
                zh: '速度（°/秒）',
                ja: '速さ（°/秒）',
            },
            min: 0,
            max: 360,
            default: 90,
        },
        reverse: {
            kind: 'boolean',
            label: {
                en: 'Reverse',
                fr: 'Sens inverse',
                es: 'Sentido inverso',
                de: 'Umgekehrt',
                pt: 'Sentido inverso',
                zh: '反向',
                ja: '逆回り',
            },
            default: false,
        },
    },
    render({ layout, time, frame, params }) {
        const speed = Number(params.speed ?? 90) * (params.reverse ? -1 : 1);
        const drawing = bounds(layout);
        const cx = drawing.x + drawing.w / 2;
        const cy = drawing.y + drawing.h / 2;
        for (const key of layout.keys) {
            const c = center(key);
            const angle = (Math.atan2(c.y - cy, c.x - cx) * 180) / Math.PI;
            frame.set(key, hsv(angle + time * speed, 1, 1));
        }
    },
});

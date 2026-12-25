// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 4515d6870c5b4435b8a0d1dc592b086a4ede190f2b8a268304ad4fc5ad8091dc
// Radial wave — a hue wave spreads in circles from the center of the keyboard,
// at the **physical** distance of the keys.
//
// "Radial" is a geometric promise, and the surveyed geometry keeps it: the space
// bar is far from the center because it is 6.25 u wide, not because it would
// take several cells — it takes one. Matrix holes no longer count as distance,
// since they take no space.
//
// The wave that counts cells is "Diagonal wave", and it is a different effect:
// it leaves a corner in diagonals. The two follow each other in the gallery.
import { bounds, center, defineEffect, hsv } from '@candeo/effects-api';
export default defineEffect({
    description: {
        en: 'A hue wave spreads in circles, at the physical distance of the keys',
        fr: 'Une onde de teinte se propage en cercles, à la distance physique des touches',
        es: 'Una onda de color se propaga en círculos, según la distancia física de las teclas',
        de: 'Eine Farbwelle breitet sich in Kreisen aus, nach dem tatsächlichen Abstand der Tasten',
        pt: 'Uma onda de cor se espalha em círculos, conforme a distância física das teclas',
        zh: '色彩波浪按按键的实际距离以圆形扩散',
        ja: '色の波が、キーの実際の距離に合わせて円形に広がる',
    },
    kinds: 'all',
    requires: ['geometry'],
    params: {
        speed: {
            kind: 'number',
            label: {
                en: 'Speed',
                fr: 'Vitesse',
                es: 'Velocidad',
                de: 'Geschwindigkeit',
                pt: 'Velocidade',
                zh: '速度',
                ja: '速さ',
            },
            min: 0,
            max: 400,
            default: 120,
        },
        scale: {
            kind: 'number',
            label: { en: 'Scale', fr: 'Échelle', es: 'Escala', de: 'Maßstab', pt: 'Escala', zh: '比例', ja: 'スケール' },
            min: 1,
            max: 60,
            default: 18,
        },
    },
    render({ layout, time, frame, params }) {
        const speed = Number(params.speed ?? 120);
        const scale = Number(params.scale ?? 18);
        // The center of the drawing, not of the matrix: on a layout without a
        // numpad it moves with it, and the wave stays centered on the device at
        // hand. `bounds` throws if the layout was not drawn, rather than letting the
        // distance be NaN and the keyboard stay dark without a word.
        const drawing = bounds(layout);
        const cx = drawing.x + drawing.w / 2;
        const cy = drawing.y + drawing.h / 2;
        // `layout.keys` only holds positions that carry an LED: matrix holes stay
        // dark, which is the right default.
        for (const key of layout.keys) {
            const c = center(key);
            const d = Math.hypot(c.x - cx, c.y - cy);
            frame.set(key, hsv(time * speed + d * scale, 1, 1));
        }
    },
});

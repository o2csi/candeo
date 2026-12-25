// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 5a26eef03176addf25ece058a3905271454dd2ce4ec06ea6abdde4044e2c2b5a
// Diagonal wave — a hue wave leaves the top-left corner and crosses the keyboard
// in diagonals.
//
// The wave from before the geometry, and an effect in its own right: its
// distance counts **steps through the matrix** (column + row), not millimetres,
// and matrix holes count as distance.
//
// It starts from a corner, not from the center, on purpose. On a keyboard 22
// cells wide and 6 high, any wave measured from the center turns into
// near-vertical bands, whatever its shape: it looked like "Radial wave". A
// corner changes the motion itself, and the two can be told apart at a glance.
//
// It reads neither `x` nor `y`: of the two waves, it is the only one that runs
// on a layout nobody has drawn.
import { defineEffect, hsv } from '@candeo/effects-api';
export default defineEffect({
    description: {
        en: 'A hue wave leaves the top-left corner and crosses the keyboard in diagonals',
        fr: 'Une onde de teinte part du coin supérieur gauche et traverse le clavier en diagonale',
        es: 'Una onda de color sale de la esquina superior izquierda y cruza el teclado en diagonal',
        de: 'Eine Farbwelle startet oben links und läuft diagonal über die Tastatur',
        pt: 'Uma onda de cor sai do canto superior esquerdo e cruza o teclado na diagonal',
        zh: '色彩波浪从左上角出发，斜向穿过键盘',
        ja: '色の波が左上から斜めにキーボードを横切る',
    },
    kinds: 'all',
    requires: ['matrix'],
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
        // `layout.keys` only holds positions that carry an LED: matrix holes stay
        // dark, which is the right default.
        for (const key of layout.keys) {
            const steps = key.col + key.row;
            // Minus: a given hue sits further from the corner as time passes, so the
            // bands move away from it.
            frame.set(key, hsv(time * speed - steps * scale, 1, 1));
        }
    },
});

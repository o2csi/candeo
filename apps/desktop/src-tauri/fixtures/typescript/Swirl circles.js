// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 656dfffd4960339c213eeea99f41327ee7df64179e1fe4b674709dc6a8074803
// Swirl circles — two glowing circles orbit the center of the keyboard, on
// opposite sides, changing hue as they turn.
//
// The orbit is an ellipse that follows the keyboard's proportions: a circle
// would leave both ends dark on a keyboard four times wider than it is tall.
import { bounds, center, defineEffect, hsv, rgb } from '@candeo/effects-api';
export default defineEffect({
    description: {
        en: 'Two glowing circles orbit the center of the keyboard',
        fr: 'Deux cercles lumineux tournent autour du centre du clavier',
        es: 'Dos círculos luminosos giran alrededor del centro del teclado',
        de: 'Zwei leuchtende Kreise umrunden die Mitte der Tastatur',
        pt: 'Dois círculos luminosos giram em torno do centro do teclado',
        zh: '两个发光圆圈围绕键盘中心旋转',
        ja: '光る 2 つの円がキーボードの中心を回る',
    },
    kinds: 'all',
    requires: ['geometry'],
    params: {
        speed: {
            kind: 'number',
            label: {
                en: 'Turns per second',
                fr: 'Tours par seconde',
                es: 'Vueltas por segundo',
                de: 'Umdrehungen pro Sekunde',
                pt: 'Voltas por segundo',
                zh: '每秒圈数',
                ja: '1 秒あたりの回転数',
            },
            min: 0,
            max: 2,
            step: 0.05,
            default: 0.25,
        },
        radius: {
            kind: 'number',
            label: {
                en: 'Glow (keys)',
                fr: 'Halo (touches)',
                es: 'Halo (teclas)',
                de: 'Schein (Tasten)',
                pt: 'Halo (teclas)',
                zh: '光晕（按键）',
                ja: 'にじみ（キー）',
            },
            min: 1,
            max: 8,
            step: 0.5,
            default: 4.5,
        },
    },
    render({ layout, time, frame, params }) {
        const speed = Number(params.speed ?? 0.25);
        const radius = Number(params.radius ?? 4.5);
        const drawing = bounds(layout);
        const cx = drawing.x + drawing.w / 2;
        const cy = drawing.y + drawing.h / 2;
        const angle = time * speed * 2 * Math.PI;
        const circles = [0, Math.PI].map((offset, i) => ({
            x: cx + Math.cos(angle + offset) * drawing.w * 0.32,
            y: cy + Math.sin(angle + offset) * drawing.h * 0.32,
            // Opposite hues, drifting together.
            color: hsv(time * 40 + i * 180, 1, 1),
        }));
        for (const key of layout.keys) {
            const c = center(key);
            let r = 0;
            let g = 0;
            let b = 0;
            for (const circle of circles) {
                const d = Math.hypot(c.x - circle.x, c.y - circle.y);
                // A falloff steeper than linear: a bright core and a soft edge.
                const k = Math.pow(Math.max(0, 1 - d / radius), 1.5);
                r += circle.color.r * k;
                g += circle.color.g * k;
                b += circle.color.b * k;
            }
            frame.set(key, rgb(r, g, b));
        }
    },
});

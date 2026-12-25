// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 84e4757e943bfb88e593d9fc367a5f85e625c0760a51da529239e6652fee1309
// Ripples — a ring spreads from every key pressed and fades as it widens.
//
// It reads key presses (`inputs: ['keys']`), which Candeo captures only while an
// effect like this one runs. Each press comes with the instant it happened, so a
// ring's radius is its age times the speed: nothing is kept between frames, and
// the preview draws the same rings as the keyboard.
//
// Distances are physical, so a ring stays round across the keyboard. At rest the
// keyboard shows the background color, which is also what the swatch samples.
import { center, defineEffect, mix } from '@candeo/effects-api';
const RING = { r: 64, g: 200, b: 255 };
const BACKGROUND = { r: 6, g: 12, b: 28 };
export default defineEffect({
    description: {
        en: 'A ring spreads from every key you press and fades as it widens',
        fr: "Un anneau part de chaque touche pressée et s'efface en grandissant",
        es: 'Un anillo sale de cada tecla que pulsas y se desvanece al crecer',
        de: 'Von jeder gedrückten Taste breitet sich ein Ring aus und verblasst dabei',
        pt: 'Um anel sai de cada tecla pressionada e some ao crescer',
        zh: '每个按下的按键都会扩散出一道光环并逐渐消失',
        ja: '押したキーから輪が広がり、薄れて消える',
    },
    kinds: 'all',
    requires: ['geometry'],
    inputs: ['keys'],
    params: {
        color: {
            kind: 'color',
            label: { en: 'Ring', fr: 'Anneau', es: 'Anillo', de: 'Ring', pt: 'Anel', zh: '光环', ja: 'リング' },
            default: RING,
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
            min: 2,
            max: 40,
            step: 1,
            default: 12,
        },
        width: {
            kind: 'number',
            label: {
                en: 'Ring width (keys)',
                fr: 'Épaisseur (touches)',
                es: 'Grosor del anillo (teclas)',
                de: 'Breite des Rings (Tasten)',
                pt: 'Largura do anel (teclas)',
                zh: '光环宽度（按键）',
                ja: '輪の幅（キー）',
            },
            min: 0.5,
            max: 4,
            step: 0.5,
            default: 1.5,
        },
        lifetime: {
            kind: 'number',
            label: {
                en: 'Lifetime (s)',
                fr: 'Durée (s)',
                es: 'Duración (s)',
                de: 'Lebensdauer (s)',
                pt: 'Duração (s)',
                zh: '持续时间（秒）',
                ja: '持続時間（秒）',
            },
            min: 0.3,
            max: 5,
            step: 0.1,
            default: 1.2,
        },
    },
    render({ layout, time, presses, frame, params }) {
        const color = params.color ?? RING;
        const background = params.background ?? BACKGROUND;
        const speed = Number(params.speed ?? 12);
        const width = Number(params.width ?? 1.5);
        const lifetime = Number(params.lifetime ?? 1.2);
        const rings = presses
            .map(({ key, at }) => ({ origin: center(key), age: time - at }))
            .filter((ring) => ring.age >= 0 && ring.age < lifetime);
        for (const key of layout.keys) {
            const c = center(key);
            let strength = 0;
            for (const ring of rings) {
                const distance = Math.hypot(c.x - ring.origin.x, c.y - ring.origin.y);
                // Lit on the circle, dark inside and outside; fading with age.
                const onRing = Math.max(0, 1 - Math.abs(distance - ring.age * speed) / width);
                strength = Math.max(strength, onRing * (1 - ring.age / lifetime));
            }
            frame.set(key, mix(background, color, strength));
        }
    },
});

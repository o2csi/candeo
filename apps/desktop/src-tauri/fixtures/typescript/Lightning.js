// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 0f7abc741b3e3fe77faeb494269d1c4d494a871fb24378ad075a3bcb65238c60
// Lightning — a dark sky, and now and then a flash that strikes somewhere along
// the keyboard and dies out, sometimes with a second flicker.
//
// Time is cut into slots; each slot holds one flash, at a moment and a place
// drawn from its number. The sky under it is never black: between two flashes
// the keyboard must still look like a storm, not like an effect that stopped.
import { bounds, center, defineEffect, mix } from '@candeo/effects-api';
const DEFAULT_SKY = { r: 4, g: 6, b: 24 };
const DEFAULT_FLASH = { r: 210, g: 225, b: 255 };
// A value in [0, 1[ for an integer, the same on every run.
function hash(n = 0) {
    const x = Math.sin(n * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
}
export default defineEffect({
    description: {
        en: 'A dark sky, and flashes that strike along the keyboard',
        fr: 'Un ciel sombre, et des éclairs qui frappent le long du clavier',
        es: 'Un cielo oscuro y relámpagos que recorren el teclado',
        de: 'Ein dunkler Himmel und Blitze, die über die Tastatur zucken',
        pt: 'Um céu escuro e relâmpagos que cortam o teclado',
        zh: '漆黑的天空，闪电划过键盘',
        ja: '暗い空と、キーボードを走る稲妻',
    },
    kinds: 'all',
    requires: ['geometry'],
    params: {
        sky: {
            kind: 'color',
            label: { en: 'Sky', fr: 'Ciel', es: 'Cielo', de: 'Himmel', pt: 'Céu', zh: '天空', ja: '空' },
            default: DEFAULT_SKY,
        },
        flash: {
            kind: 'color',
            label: { en: 'Flash', fr: 'Éclair', es: 'Relámpago', de: 'Blitz', pt: 'Relâmpago', zh: '闪电', ja: '稲妻' },
            default: DEFAULT_FLASH,
        },
        frequency: {
            kind: 'number',
            label: {
                en: 'Flashes per second',
                fr: 'Éclairs par seconde',
                es: 'Relámpagos por segundo',
                de: 'Blitze pro Sekunde',
                pt: 'Relâmpagos por segundo',
                zh: '每秒闪电次数',
                ja: '1 秒あたりの稲妻の数',
            },
            min: 0.1,
            max: 3,
            step: 0.1,
            default: 0.5,
        },
    },
    render({ layout, time, frame, params }) {
        const sky = params.sky ?? DEFAULT_SKY;
        const flash = params.flash ?? DEFAULT_FLASH;
        const slot = 1 / Math.max(0.1, Number(params.frequency ?? 0.5));
        const drawing = bounds(layout);
        // The current slot and the previous one: a flash near the end of a slot is
        // still dying out at the start of the next.
        const current = Math.floor(time / slot);
        const strikes = [current - 1, current].map((n) => {
            const start = (n + hash(n * 3 + 1) * 0.7) * slot;
            const since = time - start;
            // A fast decay, and a second, weaker flicker in two slots out of three.
            let strength = since >= 0 ? Math.exp(-since * 9) : 0;
            const flicker = since - 0.12;
            if (hash(n * 5 + 2) < 0.66 && flicker >= 0)
                strength += 0.6 * Math.exp(-flicker * 11);
            return { x: drawing.x + hash(n * 7 + 3) * drawing.w, strength: Math.min(1, strength) };
        });
        for (const key of layout.keys) {
            const c = center(key);
            let k = 0;
            for (const strike of strikes) {
                // Brightest where it strikes, the rest of the sky lit a little.
                const reach = Math.max(0.2, 1 - Math.abs(c.x - strike.x) / (drawing.w * 0.4));
                k = Math.max(k, strike.strength * reach);
            }
            frame.set(key, mix(sky, flash, k));
        }
    },
});

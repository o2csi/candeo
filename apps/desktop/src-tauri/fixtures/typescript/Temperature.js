// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 1cf33896ecd627ce3141e170c1b45241406e375ae2136e82c9fcbcbca6fd1c0e
// Temperature — the whole device from a cool colour to a hot one as the computer
// heats up (#242, `docs/design/inputs-and-automations.md` §2.4).
//
// The form people ask for most: one colour sliding on a gradient, readable
// across the room. Where the processor's temperature cannot be read without a
// driver or administrator rights, its power stands in: it follows load and
// heat within a second. Nothing read at all, the device stays at the cool
// colour, dimmed, rather than going dark and looking broken.
import { defineEffect, mix, rgb } from '@candeo/effects-api';
const COOL = { r: 0, g: 90, b: 255 };
const HOT = { r: 255, g: 30, b: 0 };
export default defineEffect({
    description: {
        en: 'The keyboard from cool to hot as the graphics card or the processor heats up',
        fr: 'Le clavier du froid au chaud à mesure que la carte graphique ou le processeur chauffe',
        es: 'El teclado pasa del frío al calor a medida que se calienta la tarjeta gráfica o el procesador',
        de: 'Die Tastatur wechselt von kühl zu heiß, wenn Grafikkarte oder Prozessor wärmer werden',
        pt: 'O teclado vai do frio ao quente conforme a placa de vídeo ou o processador esquenta',
        zh: '键盘颜色随显卡或处理器升温由冷变热',
        ja: 'グラフィックカードやプロセッサの温度に応じて寒色から暖色へ変わる',
    },
    kinds: 'all',
    inputs: ['system'],
    params: {
        follows: {
            kind: 'choice',
            label: { en: 'Follows', fr: 'Suit', es: 'Sigue', de: 'Folgt', pt: 'Segue', zh: '跟随', ja: '連動先' },
            options: [
                {
                    value: 'gpu',
                    label: {
                        en: 'Graphics card',
                        fr: 'Carte graphique',
                        es: 'Tarjeta gráfica',
                        de: 'Grafikkarte',
                        pt: 'Placa de vídeo',
                        zh: '显卡',
                        ja: 'グラフィックカード',
                    },
                },
                {
                    value: 'cpu',
                    label: {
                        en: 'Processor',
                        fr: 'Processeur',
                        es: 'Procesador',
                        de: 'Prozessor',
                        pt: 'Processador',
                        zh: '处理器',
                        ja: 'プロセッサ',
                    },
                },
            ],
            default: 'gpu',
        },
        cool: {
            kind: 'color',
            label: { en: 'Cool', fr: 'Froid', es: 'Frío', de: 'Kühl', pt: 'Frio', zh: '冷', ja: '低温' },
            default: COOL,
        },
        hot: {
            kind: 'color',
            label: { en: 'Hot', fr: 'Chaud', es: 'Caliente', de: 'Heiß', pt: 'Quente', zh: '热', ja: '高温' },
            default: HOT,
        },
    },
    render({ layout, frame, params, system }) {
        const cool = params.cool ?? COOL;
        const hot = params.hot ?? HOT;
        const level = params.follows === 'cpu' ? (system.cpuTemp ?? system.cpuPower) : system.gpuTemp;
        const colour = level === null ? mix(rgb(0, 0, 0), cool, 0.3) : mix(cool, hot, level);
        for (const key of layout.keys)
            frame.set(key, colour);
    },
});

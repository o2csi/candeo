// TypeScript 6.0.3, transpileModule for ES2020, which gives the output of 5.9.3 (Monaco 0.57.0) byte for byte on the sources of before #381. Source SHA-256: 02585e6ef568076d19485c46bc05b68d6e33d6021117bc89f10b7bd3315096ef
// Equalizer — the sound playing as bars, by frequency.
//
// Two ways to lay the bars out (`inputs: ['audio']`):
// - Columns: the sixteen bands spread across the keyboard's physical width, low
//   notes on the left, so a bar keeps its width with or without a numeric
//   keypad. Each rises from the bottom row by its band's strength. Mirrored, the
//   low notes are in the middle and each band shows on both sides, as music
//   visualisers draw it.
// - Rows: a band per row, low notes at the bottom, each growing from the left.
//   Fewer bands, as many as rows, but bars about twenty keys long rather than
//   six high: the level reads finer.
// The key at the end of a bar is lit by how far the bar reaches into it, so
// bars grow smoothly rather than a key at a time. Colours run from the low
// level's to the high level's along each bar, as a VU meter's do.
//
// With nothing playing, which is also how the swatch is sampled, only the
// background shows.
import { bounds, center, defineEffect, mix } from '@candeo/effects-api';
const LOW = { r: 40, g: 220, b: 90 };
const HIGH = { r: 255, g: 40, b: 60 };
const BACKGROUND = { r: 4, g: 8, b: 14 };
export default defineEffect({
    description: {
        en: 'The sound playing as bars, by frequency',
        fr: 'Le son joué en barres, par fréquence',
        es: 'El sonido en barras, por frecuencia',
        de: 'Der wiedergegebene Ton als Balken, nach Frequenz',
        pt: 'O som em barras, por frequência',
        zh: '以柱状图按频率显示正在播放的声音',
        ja: '再生中の音を周波数ごとのバーで表示',
    },
    kinds: 'all',
    requires: ['matrix', 'geometry'],
    inputs: ['audio'],
    params: {
        bars: {
            kind: 'choice',
            label: { en: 'Bars', fr: 'Barres', es: 'Barras', de: 'Balken', pt: 'Barras', zh: '柱形', ja: 'バー' },
            options: [
                {
                    value: 'columns',
                    label: {
                        en: 'Columns: sixteen bands, rising',
                        fr: 'Colonnes : seize bandes, qui montent',
                        es: 'Columnas: dieciséis bandas, que suben',
                        de: 'Säulen: sechzehn Bänder, die steigen',
                        pt: 'Colunas: dezesseis faixas, que sobem',
                        zh: '纵列：十六个频段，向上升起',
                        ja: '縦: 16 帯域、上へ伸びる',
                    },
                },
                {
                    value: 'mirror',
                    label: {
                        en: 'Mirrored columns: low notes in the middle',
                        fr: 'Colonnes en miroir : graves au centre',
                        es: 'Columnas en espejo: graves en el centro',
                        de: 'Gespiegelte Säulen: tiefe Töne in der Mitte',
                        pt: 'Colunas espelhadas: graves no centro',
                        zh: '镜像纵列：低音在中间',
                        ja: '左右対称の縦: 低音が中央',
                    },
                },
                {
                    value: 'rows',
                    label: {
                        en: 'Rows: a band per row, growing to the right',
                        fr: 'Lignes : une bande par rangée, vers la droite',
                        es: 'Filas: una banda por fila, hacia la derecha',
                        de: 'Reihen: ein Band pro Reihe, nach rechts wachsend',
                        pt: 'Fileiras: uma faixa por fileira, para a direita',
                        zh: '横行：每行一个频段，向右延伸',
                        ja: '横: 1 行に 1 帯域、右へ伸びる',
                    },
                },
            ],
            default: 'columns',
        },
        low: {
            kind: 'color',
            label: {
                en: 'Low level',
                fr: 'Niveau bas',
                es: 'Nivel bajo',
                de: 'Niedriger Pegel',
                pt: 'Nível baixo',
                zh: '低位',
                ja: '低レベル',
            },
            default: LOW,
        },
        high: {
            kind: 'color',
            label: {
                en: 'High level',
                fr: 'Niveau haut',
                es: 'Nivel alto',
                de: 'Hoher Pegel',
                pt: 'Nível alto',
                zh: '高位',
                ja: '高レベル',
            },
            default: HIGH,
        },
        background: {
            kind: 'color',
            label: { en: 'Background', fr: 'Fond', es: 'Fondo', de: 'Hintergrund', pt: 'Fundo', zh: '背景', ja: '背景' },
            default: BACKGROUND,
        },
    },
    render({ layout, audio, frame, params }) {
        if (layout.keys.length === 0)
            return;
        const low = params.low ?? LOW;
        const high = params.high ?? HIGH;
        const background = params.background ?? BACKGROUND;
        const area = bounds(layout);
        const rows = Math.max(...layout.keys.map((key) => key.row)) + 1;
        const count = audio.bands.length;
        // How loud a band reads is set once for everything, in Settings › Sound.
        const strength = (value = 0) => Math.min(1, value);
        if (params.bars === 'rows') {
            // The bands grouped by row, the loudest of each group: a peak reads
            // better than an average on so few bars.
            const grouped = Array.from({ length: rows }, (_, group) => {
                const from = Math.floor((group * count) / rows);
                const to = Math.max(from + 1, Math.floor(((group + 1) * count) / rows));
                return Math.max(...audio.bands.slice(from, to));
            });
            for (const key of layout.keys) {
                const length = strength(grouped[rows - 1 - key.row]) * area.w;
                const width = key.w ?? 1;
                const start = center(key).x - width / 2 - area.x;
                const filled = Math.min(1, Math.max(0, (length - start) / width));
                const shade = mix(low, high, (center(key).x - area.x) / area.w);
                frame.set(key, mix(background, shade, filled));
            }
            return;
        }
        const mirrored = params.bars === 'mirror';
        for (const key of layout.keys) {
            // How far across the keyboard, 0 to 1: from the left edge, or mirrored
            // from the middle out to either edge.
            const across = mirrored
                ? Math.abs(center(key).x - (area.x + area.w / 2)) / (area.w / 2)
                : (center(key).x - area.x) / area.w;
            const band = Math.min(count - 1, Math.floor(across * count));
            const height = strength(audio.bands[band]) * rows;
            // Rows counted from the bottom: the bottom row is 0.
            const fromBottom = rows - 1 - key.row;
            const filled = Math.min(1, Math.max(0, height - fromBottom));
            const shade = mix(low, high, rows > 1 ? fromBottom / (rows - 1) : 0);
            frame.set(key, mix(background, shade, filled));
        }
    },
});

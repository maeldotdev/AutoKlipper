// Emojis in burned-in text are drawn here, in the app's own webview, because the video tool can only
// draw them in one colour. Flags are left alone: Windows has no flag pictures.

const IS_EMOJI = /\p{Emoji_Presentation}|\p{Extended_Pictographic}️|⃣/u
const IS_FLAG = /\p{Regional_Indicator}/u

export function emojisIn(texts: string[]): string[] {
  const found = new Set<string>()
  const split = new Intl.Segmenter()
  for (const text of texts)
    for (const { segment } of split.segment(text)) if (IS_EMOJI.test(segment) && !IS_FLAG.test(segment)) found.add(segment)
  return [...found]
}

export async function emojiImages(texts: string[]): Promise<{ text: string; png: number[] }[]> {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 160
  const g = canvas.getContext('2d')
  const out: { text: string; png: number[] }[] = []
  for (const text of emojisIn(texts).slice(0, 200)) {
    if (!g) break
    g.clearRect(0, 0, 160, 160)
    g.font = '128px "Segoe UI Emoji"'
    g.textAlign = 'center'
    g.textBaseline = 'middle'
    g.fillText(text, 80, 88)
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/png'))
    if (blob) out.push({ text, png: [...new Uint8Array(await blob.arrayBuffer())] })
  }
  return out
}

import { Smile } from 'lucide-react'
import { Button } from '@/components/ui/Button'
import { Popover } from '@/components/ui/Overlays'

// A short list for quick use. No flags: Windows cannot draw them. Windows key + period has the rest.
const EMOJIS = '😂 🤣 😭 😍 🥰 😎 🤔 😳 😱 🤯 😡 🥶 🥵 😴 🤫 🙄 💀 👀 🔥 💯 ✨ ⚡ 💥 🎉 ❤️ 💔 👍 👎 👏 🙏 💪 🤝 👉 👇 ✅ ❌ ⚠️ ❓ ❗ 🚀 💰 🏆 🎮 🎯 🎵 📌 ⏰ 🐐'.split(' ')

export function EmojiButton({ label, onPick }: { label: string; onPick: (emoji: string) => void }) {
  return (
    <Popover
      width={304}
      trigger={<Button variant="ghost" size="icon" aria-label={label}><Smile size={16} /></Button>}
    >
      <div className="grid grid-cols-8 gap-0.5 p-2">
        {EMOJIS.map((e) => (
          <button key={e} type="button" onClick={() => onPick(e)} className="no-drag h-9 rounded-md text-[20px] leading-none hover:bg-sh">
            {e}
          </button>
        ))}
      </div>
      <p className="border-t border-line px-3 py-2 text-meta text-t3">For more, press Windows key + period in the text box.</p>
    </Popover>
  )
}

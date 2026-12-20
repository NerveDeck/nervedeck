import * as React from "react"
import * as SliderPrimitive from "@radix-ui/react-slider"

import { cn } from "@/lib/utils"

// `default`: the stock shadcn slider.
// `mica`: the deck canvas slider, styled by the canvas palette (styles.css).
const VARIANTS = {
  default: {
    root: "",
    track: cn(
      "relative grow overflow-hidden rounded-full bg-muted",
      "data-[orientation=horizontal]:h-1.5 data-[orientation=horizontal]:w-full",
      "data-[orientation=vertical]:h-full data-[orientation=vertical]:w-1.5",
    ),
    range:
      "absolute bg-primary data-[orientation=horizontal]:h-full data-[orientation=vertical]:bottom-0 data-[orientation=vertical]:w-full",
    thumb:
      "block h-[18px] w-[18px] rounded-full border-0 bg-white shadow-[0_1px_3px_rgb(0_0_0/0.3),0_0_0_0.5px_rgb(0_0_0/0.08)] transition-transform duration-150 ease-[var(--ease-out)] hover:scale-105 active:scale-110 focus-visible:outline-none focus-visible:ring-[3px] focus-visible:ring-ring/40 disabled:pointer-events-none disabled:opacity-50",
  },
  mica: {
    root: "deck-mica-slider-root",
    track: cn(
      "deck-mica-slider-track",
      "data-[orientation=horizontal]:h-1.5 data-[orientation=horizontal]:w-full",
      "data-[orientation=vertical]:h-full data-[orientation=vertical]:w-1.5",
    ),
    range:
      "deck-mica-slider-range absolute data-[orientation=horizontal]:h-full data-[orientation=vertical]:bottom-0 data-[orientation=vertical]:w-full",
    thumb:
      "deck-mica-slider-thumb block transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:ring-offset-0 disabled:pointer-events-none disabled:opacity-50",
  },
}

const Slider = React.forwardRef(({ className, variant = "default", ...props }, ref) => {
  const styles = VARIANTS[variant] ?? VARIANTS.default
  return (
    <SliderPrimitive.Root
      ref={ref}
      className={cn(
        "relative flex touch-none select-none items-center",
        "data-[orientation=horizontal]:w-full data-[orientation=vertical]:h-full data-[orientation=vertical]:flex-col",
        styles.root,
        className,
      )}
      {...props}>
      <SliderPrimitive.Track className={styles.track}>
        <SliderPrimitive.Range className={styles.range} />
      </SliderPrimitive.Track>
      <SliderPrimitive.Thumb className={styles.thumb} />
    </SliderPrimitive.Root>
  )
})
Slider.displayName = SliderPrimitive.Root.displayName

export { Slider }

import { watch, type Ref } from 'vue'

/*
 * CPR stretches the plugin iframe to its full content height and scrolls the
 * outer page, so `position: fixed` centres on the whole list, not the screen.
 * The sandbox hides the host's scroll offset, but an IntersectionObserver still
 * reports which part of the iframe is on screen. That part is published as
 * --visible-top / --visible-bottom insets, which the dialog rules in style.css use.
 */
let probe: HTMLElement | undefined

function observeOnce(done: (visible: boolean) => void) {
  if (!probe) {
    probe = document.createElement('div')
    probe.setAttribute('aria-hidden', 'true')
    probe.style.cssText = 'position:fixed;inset:0;visibility:hidden;pointer-events:none'
    document.body.append(probe)
  }
  // A new observer always reports once, even when the visible share is unchanged.
  const observer = new IntersectionObserver(entries => {
    observer.disconnect()
    const { boundingClientRect: full, intersectionRect: seen } = entries[entries.length - 1]
    const visible = seen.height > 0 && seen.width > 0
    if (visible) {
      const root = document.documentElement.style
      root.setProperty('--visible-left', `${Math.round(seen.left - full.left)}px`)
      root.setProperty('--visible-right', `${Math.round(full.right - seen.right)}px`)
      root.setProperty('--visible-top', `${Math.round(seen.top - full.top)}px`)
      root.setProperty('--visible-bottom', `${Math.round(full.bottom - seen.bottom)}px`)
    }
    done(visible)
  })
  observer.observe(probe)
  return () => observer.disconnect()
}

/** Wait for an actual measurement before allowing focus, including after a
 * background tab resumes. Keep tracking as long as the host can scroll. */
export function useVisibleArea(on: Ref<boolean>, ready?: () => void) {
  watch(on, (active, _, onCleanup) => {
    if (!active) return
    let frame = 0, stopped = false, measured = false
    const track = () => {
      cancel = observeOnce(visible => {
        if (stopped) return
        if (visible && !measured) {
          measured = true
          ready?.()
        }
        frame = requestAnimationFrame(track)
      })
    }
    let cancel: () => void
    track()
    onCleanup(() => {
      stopped = true
      cancelAnimationFrame(frame)
      cancel()
    })
  }, { immediate: true })
}

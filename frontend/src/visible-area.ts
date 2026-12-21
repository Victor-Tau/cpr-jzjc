import { onScopeDispose, watch, type Ref } from 'vue'

/*
 * CPR stretches the plugin iframe to its full content height and scrolls the
 * outer page, so `position: fixed` centres on the whole list, not the screen.
 * The sandbox hides the host's scroll offset, but an IntersectionObserver still
 * reports which part of the iframe is on screen. That part is published as
 * --visible-top / --visible-bottom insets, which the dialog rules in style.css use.
 */
let probe: HTMLElement | undefined

function observeOnce(done: () => void) {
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
    if (seen.height > 0) {
      const root = document.documentElement.style
      root.setProperty('--visible-top', `${Math.round(seen.top - full.top)}px`)
      root.setProperty('--visible-bottom', `${Math.round(full.bottom - seen.bottom)}px`)
    }
    done()
  })
  observer.observe(probe)
  return () => observer.disconnect()
}

/** Measure before opening: a dialog focuses itself at once, and focus scrolls the host to it. */
export function measureVisibleArea() {
  return new Promise<void>(resolve => {
    const timer = setTimeout(resolve, 150) // Hidden tabs do not deliver observer callbacks.
    observeOnce(() => { clearTimeout(timer); resolve() })
  })
}

/** Keep the insets current while `on` is true, so dialogs follow host scrolling. */
export function useVisibleArea(on: Ref<boolean>) {
  let frame = 0, cancel = () => {}
  const stop = () => { cancelAnimationFrame(frame); cancel() }
  const track = () => { cancel = observeOnce(() => { frame = requestAnimationFrame(track) }) }
  watch(on, value => { stop(); if (value) track() })
  onScopeDispose(stop)
}

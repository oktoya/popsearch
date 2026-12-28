// Web only: horizontal swipes between the pages below the bar.

export interface SwipePages {
  // The page on screen now.
  element: () => HTMLElement;
  // step 1 = next page (swipe left), -1 = previous page (swipe right).
  canMove: (step: 1 | -1) => boolean;
  move: (step: 1 | -1) => void;
}

const LOCK_PX = 10;
const DISTANCE_RATIO = 0.2;
const FLICK_PX = 30;
const FLICK_PX_PER_MS = 0.3;
// The end of the gesture whose speed makes a flick.
const FLICK_WINDOW_MS = 100;
const EDGE_RESISTANCE = 0.3;
const SLIDE_MS = 180;

// The elements that scroll the pages up and down.
const SCROLLERS = "#results, #history-list, #history-view-body, #settings";

function overflowsSideways(el: Element) {
  return el.scrollWidth - el.clientWidth > 1;
}

// True when a horizontal drag from here has to scroll something (code, a wide table).
function scrollsSideways(start: Element): boolean {
  const scroller = start.closest(SCROLLERS);
  let contentWidth = Infinity;
  if (scroller) {
    const style = getComputedStyle(scroller);
    contentWidth =
      scroller.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
  }
  let wide = false;
  for (let el: Element | null = start; el && el !== document.body; el = el.parentElement) {
    // A page itself scrolls sideways only because of wide content, e.g. a table.
    if (el === scroller) return wide && overflowsSideways(el);
    if (overflowsSideways(el) && /auto|scroll/.test(getComputedStyle(el).overflowX)) return true;
    if (el.getBoundingClientRect().width > contentWidth + 1) wide = true;
  }
  return false;
}

function hasSelection() {
  const selection = window.getSelection();
  return !!selection && !selection.isCollapsed && selection.toString() !== "";
}

// Returns a function that drops the running gesture.
export function initSwipe(pages: SwipePages): () => void {
  interface Gesture {
    id: number;
    target: EventTarget;
    x: number;
    y: number;
    time: number;
    // Recent positions, the first one at least FLICK_WINDOW_MS old when there is such.
    track: { x: number; time: number }[];
    // The vertical scroll position at the start.
    scroller: Element | null;
    scrollTop: number;
    windowY: number;
    page: HTMLElement;
    horizontal: boolean;
    // Dropped: the page is no longer moved.
    dead: boolean;
  }
  let gesture: Gesture | null = null;
  let sliding: HTMLElement | null = null;
  let slideTimer = 0;

  const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  function reset(el: HTMLElement) {
    el.style.transition = "";
    el.style.transform = "";
  }

  // Ends a running animation.
  function settle() {
    clearTimeout(slideTimer);
    if (sliding) reset(sliding);
    sliding = null;
  }

  // Animates the page from the given offset to its place.
  function slide(el: HTMLElement, from: number) {
    settle();
    if (reducedMotion()) {
      reset(el);
      return;
    }
    el.style.transition = "none";
    el.style.transform = `translateX(${from}px)`;
    void el.offsetWidth;
    el.style.transition = `transform ${SLIDE_MS}ms ease-out`;
    el.style.transform = "translateX(0)";
    sliding = el;
    slideTimer = window.setTimeout(settle, SLIDE_MS + 20);
  }

  function drop() {
    if (!gesture || gesture.dead) return;
    gesture.dead = true;
    reset(gesture.page);
  }

  function detach() {
    if (!gesture) return;
    const { target } = gesture;
    target.removeEventListener("touchmove", onMove);
    target.removeEventListener("touchend", onEnd);
    target.removeEventListener("touchcancel", onCancel);
    gesture = null;
  }

  function findTouch(list: TouchList) {
    return Array.from(list).find((t) => t.identifier === gesture?.id);
  }

  // Adds a position and forgets those that are no longer needed.
  function record(track: Gesture["track"], x: number, time: number) {
    track.push({ x, time });
    while (track.length > 1 && track[1].time <= time - FLICK_WINDOW_MS) track.shift();
  }

  // Pixels per millisecond over the last FLICK_WINDOW_MS. A resting finger sends no
  // events: it was still where it was last reported.
  function speed({ track, time: start }: Gesture, x: number, time: number) {
    let from = track[0].x;
    for (const p of track) if (p.time <= time - FLICK_WINDOW_MS) from = p.x;
    const duration = Math.min(FLICK_WINDOW_MS, time - start);
    return duration > 0 ? (x - from) / duration : 0;
  }

  function hasScrolled({ scroller, scrollTop, windowY }: Gesture) {
    return (scroller?.scrollTop ?? 0) !== scrollTop || window.scrollY !== windowY;
  }

  function onMove(event: Event) {
    const e = event as TouchEvent;
    const touch = findTouch(e.changedTouches);
    if (!gesture || !touch) return;
    if (gesture.dead) {
      if (gesture.horizontal && e.cancelable) e.preventDefault();
      return;
    }
    const dx = touch.clientX - gesture.x;
    const dy = touch.clientY - gesture.y;
    // A history row is being dragged: not a swipe.
    if (document.querySelector(".history-item.dragging")) {
      drop();
      return;
    }
    record(gesture.track, touch.clientX, e.timeStamp);
    if (!gesture.horizontal) {
      if (Math.max(Math.abs(dx), Math.abs(dy)) < LOCK_PX) return;
      // Otherwise the rest of the gesture belongs to the vertical scroll.
      // An event that cannot be cancelled matters only if the browser is scrolling; while
      // it can be, a change of the position is the answer following itself.
      const scrolling = !e.cancelable && hasScrolled(gesture);
      if (Math.abs(dx) <= Math.abs(dy) || scrolling || hasSelection()) {
        gesture.dead = true;
        return;
      }
      gesture.horizontal = true;
    }
    if (e.cancelable) e.preventDefault();
    const offset = pages.canMove(dx < 0 ? 1 : -1) ? dx : dx * EDGE_RESISTANCE;
    gesture.page.style.transform = `translateX(${offset}px)`;
  }

  function onEnd(event: Event) {
    const e = event as TouchEvent;
    const touch = findTouch(e.changedTouches);
    if (!gesture || !touch) return;
    const ended = gesture;
    const { page, horizontal, dead, x } = ended;
    detach();
    if (!horizontal) return;
    // No click on what is under the finger.
    if (e.cancelable) e.preventDefault();
    if (dead) return;
    const dx = touch.clientX - x;
    const distance = Math.abs(dx);
    const step = dx < 0 ? 1 : -1;
    const far = distance > window.innerWidth * DISTANCE_RATIO;
    const flick =
      distance > FLICK_PX &&
      speed(ended, touch.clientX, e.timeStamp) * Math.sign(dx) > FLICK_PX_PER_MS;
    if ((far || flick) && pages.canMove(step)) {
      reset(page);
      // The keyboard closes with the page it belonged to.
      const focused = document.activeElement;
      if (focused instanceof HTMLElement && focused.matches("input, textarea, select")) {
        focused.blur();
      }
      pages.move(step);
      slide(pages.element(), step * window.innerWidth);
    } else {
      slide(page, pages.canMove(step) ? dx : dx * EDGE_RESISTANCE);
    }
  }

  function onCancel() {
    if (!gesture) return;
    const { page, horizontal, dead } = gesture;
    const from = new DOMMatrix(getComputedStyle(page).transform).m41;
    detach();
    if (horizontal && !dead) slide(page, from);
  }

  // There from the start: iOS Safari may treat listeners added during a touch as passive,
  // and then the moves cannot be cancelled.
  document.body.addEventListener("touchmove", () => {}, { passive: false });

  document.body.addEventListener(
    "touchstart",
    (e) => {
      // A second finger: not a swipe.
      if (e.touches.length > 1) {
        drop();
        return;
      }
      // A gesture whose end never arrived.
      drop();
      detach();
      const target = e.target;
      if (!(target instanceof Element)) return;
      if (target.closest("#bar, #chips, input, textarea, select")) return;
      if (hasSelection() || scrollsSideways(target)) return;
      settle();
      const touch = e.touches[0];
      const scroller = target.closest(SCROLLERS);
      gesture = {
        id: touch.identifier,
        target,
        x: touch.clientX,
        y: touch.clientY,
        time: e.timeStamp,
        track: [{ x: touch.clientX, time: e.timeStamp }],
        scroller,
        scrollTop: scroller?.scrollTop ?? 0,
        windowY: window.scrollY,
        page: pages.element(),
        horizontal: false,
        dead: false,
      };
      // On the target itself: its events arrive even when it is removed meanwhile.
      target.addEventListener("touchmove", onMove, { passive: false });
      target.addEventListener("touchend", onEnd, { passive: false });
      target.addEventListener("touchcancel", onCancel);
    },
    { passive: true },
  );

  return drop;
}

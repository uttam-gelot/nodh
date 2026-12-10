import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";

/**
 * Where a card sits inside the board, in board pixels. Lines start and end at `x`; `left`
 * and `right` are the card's own edges, for a line that passes through it.
 */
export type CardAnchor = { x: number; top: number; bottom: number; left: number; right: number };

/** Keeps a line end inside its row, so a card scrolled out of view still points the way. */
const ROW_INSET = 12;

function sameAnchors(a: Map<string, CardAnchor>, b: Map<string, CardAnchor>) {
  if (a.size !== b.size) return false;
  for (const [key, next] of b) {
    const prev = a.get(key);
    if (
      !prev ||
      prev.x !== next.x ||
      prev.top !== next.top ||
      prev.bottom !== next.bottom ||
      prev.left !== next.left ||
      prev.right !== next.right
    ) {
      return false;
    }
  }
  return true;
}

/**
 * Measures every registered card relative to the board. It measures again when the board
 * or a card resizes, a row scrolls, or `version` changes (cards added or removed), so the
 * SVG lines stay attached to their cards.
 */
export function useCardAnchors(boardRef: RefObject<HTMLElement | null>, version: string) {
  const elements = useRef(new Map<string, HTMLElement>());
  const callbacks = useRef(new Map<string, (element: HTMLElement | null) => void>());
  const [anchors, setAnchors] = useState<Map<string, CardAnchor>>(() => new Map());
  const observer = useRef<ResizeObserver | null>(null);

  const measure = useCallback(() => {
    const board = boardRef.current;
    if (!board) return;
    const box = board.getBoundingClientRect();
    const next = new Map<string, CardAnchor>();
    for (const [key, element] of elements.current) {
      const rect = element.getBoundingClientRect();
      const row = element.parentElement?.getBoundingClientRect() ?? box;
      const center = Math.min(
        Math.max(rect.left + rect.width / 2, row.left + ROW_INSET),
        row.right - ROW_INSET,
      );
      next.set(key, {
        x: Math.round(center - box.left),
        top: Math.round(rect.top - box.top),
        bottom: Math.round(rect.bottom - box.top),
        left: Math.round(rect.left - box.left),
        right: Math.round(rect.right - box.left),
      });
    }
    setAnchors((prev) => (sameAnchors(prev, next) ? prev : next));
  }, [boardRef]);

  useLayoutEffect(measure, [measure, version]);

  useEffect(() => {
    const board = boardRef.current;
    if (!board) return;
    let frame = 0;
    const schedule = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    };
    const resize = new ResizeObserver(schedule);
    resize.observe(board);
    // A card can grow on its own (the hub when a panel beside it loads), so watch each one.
    for (const element of elements.current.values()) resize.observe(element);
    observer.current = resize;
    // Scroll does not bubble; capture catches every row's horizontal scroll.
    board.addEventListener("scroll", schedule, true);
    window.addEventListener("resize", schedule);
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      observer.current = null;
      board.removeEventListener("scroll", schedule, true);
      window.removeEventListener("resize", schedule);
    };
  }, [boardRef, measure]);

  /** A stable ref callback per card, so React does not detach and reattach it each render. */
  const register = useCallback((key: string) => {
    let callback = callbacks.current.get(key);
    if (!callback) {
      callback = (element) => {
        const previous = elements.current.get(key);
        if (previous) observer.current?.unobserve(previous);
        if (element) {
          elements.current.set(key, element);
          observer.current?.observe(element);
        } else {
          elements.current.delete(key);
        }
      };
      callbacks.current.set(key, callback);
    }
    return callback;
  }, []);

  return { anchors, register };
}

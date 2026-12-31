// 右クリックのメニュー。押した場所（何もないところ・箱・部品・線）に合わせて、App が項目を決めて開く。
// 外を押す・Esc・ホイール・窓の大きさが変わると閉じる。上下の矢印で項目を移り、Enter で選ぶ。

import { useEffect, useLayoutEffect, useRef } from "react";
import { create } from "zustand";

/** 項目。null は区切りの線。 */
export type MenuItem = { label: string; hint?: string; keys?: string; run: () => void } | null;

interface MenuAt {
  x: number;
  y: number;
  items: MenuItem[];
}

const useMenu = create<MenuAt | null>(() => null);

export function openMenu(at: MenuAt) {
  useMenu.setState(at, true);
}

export function closeMenu() {
  useMenu.setState(null, true);
}

export function ContextMenu() {
  const menu = useMenu();
  const el = useRef<HTMLDivElement>(null);
  // 開く前に操作していたところ。閉じたらそこへ戻す
  const back = useRef<Element | null>(null);

  // 画面の端からはみ出さないよう、大きさを測ってから置き、最初の項目に合わせる
  useLayoutEffect(() => {
    const box = el.current;
    if (!menu || !box) return;
    const r = box.getBoundingClientRect();
    box.style.left = `${Math.max(8, Math.min(menu.x, innerWidth - r.width - 8))}px`;
    box.style.top = `${Math.max(8, Math.min(menu.y, innerHeight - r.height - 8))}px`;
    back.current ??= document.activeElement;
    box.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
  }, [menu]);

  useEffect(() => {
    if (!menu) {
      if (back.current instanceof HTMLElement && back.current.isConnected) back.current.focus();
      back.current = null;
      return;
    }
    const outside = (e: PointerEvent) => {
      if (!el.current?.contains(e.target as Node)) closeMenu();
    };
    const key = (e: KeyboardEvent) => {
      const items = [...(el.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]") ?? [])];
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      if (e.key === "Escape" || e.key === "Tab") {
        e.preventDefault();
        e.stopPropagation();
        closeMenu();
      } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const step = e.key === "ArrowDown" ? 1 : -1;
        items[(at + step + items.length) % items.length]?.focus();
      } else if (e.key === "Home" || e.key === "End") {
        e.preventDefault();
        items[e.key === "Home" ? 0 : items.length - 1]?.focus();
      }
    };
    addEventListener("pointerdown", outside, true);
    addEventListener("keydown", key, true);
    addEventListener("wheel", closeMenu, { passive: true });
    addEventListener("resize", closeMenu);
    addEventListener("blur", closeMenu);
    return () => {
      removeEventListener("pointerdown", outside, true);
      removeEventListener("keydown", key, true);
      removeEventListener("wheel", closeMenu);
      removeEventListener("resize", closeMenu);
      removeEventListener("blur", closeMenu);
    };
  }, [menu]);

  if (!menu) return null;
  return (
    <div
      ref={el}
      role="menu"
      className="ctx"
      style={{ left: menu.x, top: menu.y }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {menu.items.map((item, i) =>
        item ? (
          <button
            // 項目は開くたびに作りなおすので、並び順で十分
            key={i}
            type="button"
            role="menuitem"
            // 読み上げの名前は項目の名前だけにし、キーは aria-keyshortcuts で伝える
            aria-label={item.label}
            aria-keyshortcuts={item.keys}
            onClick={() => {
              closeMenu();
              item.run();
            }}
          >
            <span>{item.label}</span>
            {item.hint && <kbd>{item.hint}</kbd>}
          </button>
        ) : (
          <hr key={i} />
        ),
      )}
    </div>
  );
}

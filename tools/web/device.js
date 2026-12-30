// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
// Which devices open the browser editor view only, and the line that says so. One rule for every page.

/** Touch without a mouse, trackpad or pen. The size of window or screen does not count: a narrow window,
 * a zoomed page and a scaled laptop screen edit, and so does a tablet with a trackpad. */
export function lookOnly(w = globalThis) {
  return w.navigator?.maxTouchPoints > 0 && !w.matchMedia?.("(any-pointer: fine)").matches;
}

// said, button, close
const T = {
  en: ["View only on this device", "Edit anyway", "Close"],
  ar: ["للعرض فقط على هذا الجهاز", "التعديل على أي حال", "إغلاق"],
  bg: ["Само преглед на това устройство", "Редактиране въпреки това", "Затваряне"],
  bn: ["এই ডিভাইসে শুধু দেখা যায়", "তবুও সম্পাদনা করুন", "বন্ধ করুন"],
  cs: ["Na tomto zařízení jen k prohlížení", "Přesto upravovat", "Zavřít"],
  da: ["Kun visning på denne enhed", "Rediger alligevel", "Luk"],
  de: ["Auf diesem Gerät nur Ansicht", "Trotzdem bearbeiten", "Schließen"],
  el: ["Μόνο προβολή σε αυτή τη συσκευή", "Επεξεργασία ούτως ή άλλως", "Κλείσιμο"],
  es: ["Solo lectura en este dispositivo", "Editar de todos modos", "Cerrar"],
  et: ["Selles seadmes ainult vaatamiseks", "Muuda siiski", "Sulge"],
  fa: ["در این دستگاه فقط مشاهده", "با این حال ویرایش شود", "بستن"],
  fi: ["Tällä laitteella vain katselu", "Muokkaa silti", "Sulje"],
  fil: ["Pagtingin lang sa device na ito", "I-edit pa rin", "Isara"],
  fr: ["Lecture seule sur cet appareil", "Modifier quand même", "Fermer"],
  he: ["צפייה בלבד במכשיר זה", "לערוך בכל זאת", "סגירה"],
  hi: ["इस डिवाइस पर केवल देखने के लिए", "फिर भी संपादित करें", "बंद करें"],
  hr: ["Na ovom uređaju samo pregled", "Ipak uredi", "Zatvori"],
  hu: ["Ezen az eszközön csak megtekintés", "Szerkesztés mégis", "Bezárás"],
  id: ["Hanya lihat di perangkat ini", "Tetap edit", "Tutup"],
  it: ["Sola visualizzazione su questo dispositivo", "Modifica comunque", "Chiudi"],
  ja: ["このデバイスでは表示のみ", "それでも編集する", "閉じる"],
  kk: ["Бұл құрылғыда тек қарау", "Бәрібір өңдеу", "Жабу"],
  ko: ["이 기기에서는 보기 전용", "그래도 편집", "닫기"],
  ky: ["Бул түзмөктө көрүү гана", "Баары бир түзөтүү", "Жабуу"],
  mn: ["Энэ төхөөрөмж дээр зөвхөн үзнэ", "Гэсэн ч засах", "Хаах"],
  nl: ["Alleen bekijken op dit apparaat", "Toch bewerken", "Sluiten"],
  no: ["Bare visning på denne enheten", "Rediger likevel", "Lukk"],
  pl: ["Na tym urządzeniu tylko podgląd", "Edytuj mimo to", "Zamknij"],
  pt: ["Somente visualização neste dispositivo", "Editar mesmo assim", "Fechar"],
  ro: ["Doar vizualizare pe acest dispozitiv", "Editează oricum", "Închide"],
  ru: ["На этом устройстве только просмотр", "Всё равно редактировать", "Закрыть"],
  sv: ["Endast visning på den här enheten", "Redigera ändå", "Stäng"],
  th: ["ดูได้อย่างเดียวบนอุปกรณ์นี้", "แก้ไขต่อไป", "ปิด"],
  tr: ["Bu cihazda yalnızca görüntüleme", "Yine de düzenle", "Kapat"],
  uk: ["На цьому пристрої лише перегляд", "Усе одно редагувати", "Закрити"],
  ur: ["اس ڈیوائس پر صرف دیکھنے کے لیے", "پھر بھی ترمیم کریں", "بند کریں"],
  uz: ["Bu qurilmada faqat ko'rish", "Baribir tahrirlash", "Yopish"],
  vi: ["Chỉ xem trên thiết bị này", "Vẫn chỉnh sửa", "Đóng"],
  zh: ["此设备上仅供查看", "仍要编辑", "关闭"],
};
const SAME = { nb: "no", nn: "no", iw: "he", tl: "fil" };

/** The line at the bottom of `parent`; `onEdit` runs when the person chooses to edit all the same. */
export function lookOnlyNote(parent, { lang = "en", dark = false, onEdit, onClose }) {
  const base = String(lang || "en").toLowerCase().split(/[-_]/)[0];
  const code = SAME[base] || base;
  const [said, edit, close] = T[code] || T.en;
  const box = document.createElement("div");
  box.setAttribute("role", "status");
  box.setAttribute("dir", ["ar", "fa", "he", "ur"].includes(code) ? "rtl" : "ltr");
  box.style.cssText = `position:absolute;inset:auto 12px 64px;width:fit-content;margin:0 auto;z-index:1;display:flex;align-items:center;gap:8px;padding:4px 4px 4px 14px;border-radius:8px;font:14px/1.3 system-ui,sans-serif;box-shadow:0 2px 12px #0004;background:${dark ? "#262626" : "#fff"};color:${dark ? "#eee" : "#222"}`;
  const text = document.createElement("span");
  text.textContent = said;
  const button = (label, hint, css, fn) => {
    const b = document.createElement("button");
    b.setAttribute("type", "button");
    b.setAttribute("aria-label", hint);
    b.style.cssText = `min-height:44px;padding:6px 12px;border:0;border-radius:6px;font:inherit;cursor:pointer;${css}`;
    b.textContent = label;
    b.addEventListener("click", () => {
      box.remove();
      fn?.();
    });
    return b;
  };
  box.append(text, button(edit, edit, "background:#2f6fde;color:#fff", onEdit), button("×", close, "min-width:44px;background:transparent;color:inherit", onClose));
  parent.appendChild(box);
  return box;
}

// Touch: two fingers pinch and pan, a long press opens the context menu (the editor reads these as a
// touchpad pinch, a two-finger scroll and a right click, so the page turns the fingers into those);
// the properties and the remark of the selection are a sheet of the page, not of the canvas.
const LONG_PRESS_PX = 10; // a finger that moves more is a drag, not a press
const longPressMs = () => globalThis.__DDC_LONGPRESS_MS ?? 500;
const HOLD_MS = 150; // hold: how long one finger waits for a second before the editor gets it

/** Fingers on `target` (the editor's wrapper) for the canvas under it. One finger passes through
 * (tap selects, drag draws); a finger held still opens the context menu; two fingers become a
 * pinch and a pan that the editor reads as a touchpad (ctrl + wheel, pixel wheel), and the editor
 * itself sees neither finger. Returns the function that takes the listeners off.
 * `hold` (the standalone pages): the editor sees no finger at all. One finger reaches it as a mouse,
 * a moment late, so a second finger finds nothing pressed or placed that would have to be undone. */
export function attachTouch(target, canvas, { hold = false } = {}) {
  if (!target?.addEventListener) return () => {}; // a page without this element, as in a test harness
  const fingers = new Map(); // pointerId -> {x, y}
  let pressed = null; // the single finger that may become a long press: {id, x, y, timer}
  let spent = false; // this touch became a long press or a two-finger gesture: the rest of it is ours
  let last = null; // centroid and spread at the previous move of a gesture

  let held = null; // hold: the first finger, not yet told to the editor: {id, x, y, timer}
  let drawing = null; // hold: the finger the editor has as its mouse: its id
  let kind = "mouse"; // hold: what the last pointer was, so a pen keeps its touch events
  const make = (Kind, type, init) => {
    const ev = new (globalThis[Kind] || globalThis.MouseEvent)(type, { bubbles: true, cancelable: true, composed: true, ...init });
    ev.ddcTouch = true; // ours: the listeners below let it pass
    return ev;
  };
  const send = (Kind, type, init) => canvas.dispatchEvent(make(Kind, type, init));
  const spread = () => {
    const [a, b] = [...fingers.values()];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, d: Math.hypot(a.x - b.x, a.y - b.y) || 1 };
  };

  const mouse = (Kind, type, x, y, buttons) =>
    send(Kind, type, { clientX: x, clientY: y, screenX: x, screenY: y, pointerId: 1, pointerType: "mouse", isPrimary: true, button: 0, buttons });
  const drop = () => {
    clearTimeout(held?.timer);
    held = null;
  };
  function give() {
    const h = held;
    if (!h) return;
    drop();
    drawing = h.id;
    mouse("PointerEvent", "pointerdown", h.x, h.y, 1);
  }
  /** The editor's mouse lifts where it is and leaves, as a finger does. */
  function lift(x, y) {
    drawing = null;
    mouse("PointerEvent", "pointerup", x, y, 0);
    mouse("MouseEvent", "mouseleave", x, y, 0);
  }

  function longPress() {
    const p = pressed;
    pressed = null;
    if (!p || fingers.size !== 1) return;
    spent = true;
    const at = { clientX: p.x, clientY: p.y, screenX: p.x, screenY: p.y };
    // the finger lifts as a tap (selects what is under it), then the secondary button clicks there
    give();
    drawing = null;
    send("PointerEvent", "pointerup", { ...at, pointerId: p.id, pointerType: "touch", isPrimary: true, button: 0, buttons: 0 });
    send("PointerEvent", "pointerdown", { ...at, pointerId: p.id + 1000, pointerType: "mouse", isPrimary: true, button: 2, buttons: 2 });
    send("PointerEvent", "pointerup", { ...at, pointerId: p.id + 1000, pointerType: "mouse", isPrimary: true, button: 2, buttons: 0 });
    send("MouseEvent", "contextmenu", { ...at, button: 2, buttons: 0 });
    globalThis.navigator?.vibrate?.(15);
  }

  const ours = (e) => e.ddcTouch || e.pointerType !== "touch";
  const take = (e) => {
    e.stopImmediatePropagation();
    e.preventDefault?.();
  };

  const down = (e) => {
    if (e.ddcTouch) return;
    kind = e.pointerType;
    if (ours(e) || (hold && e.target !== canvas)) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (fingers.size === 1) {
      spent = false;
      clearTimeout(pressed?.timer);
      pressed = { id: e.pointerId, x: e.clientX, y: e.clientY, timer: setTimeout(longPress, longPressMs()) };
      if (hold) {
        held = { id: e.pointerId, x: e.clientX, y: e.clientY, timer: setTimeout(give, HOLD_MS) };
        take(e);
      }
      return;
    }
    // a finger that already draws stays a drawing finger: undoing its press could place a point
    if (hold && drawing !== null) return take(e);
    drop();
    // a second finger: the first one's press, already with the editor, is called off
    if (fingers.size === 2) {
      clearTimeout(pressed?.timer);
      pressed = null;
      if (!spent && !hold) {
        const [id, f] = [...fingers.entries()][0];
        send("PointerEvent", "pointercancel", { pointerId: id, pointerType: "touch", isPrimary: true, clientX: f.x, clientY: f.y });
      }
      spent = true;
      last = spread();
    }
    take(e);
  };
  const move = (e) => {
    if (ours(e) || !fingers.has(e.pointerId)) return;
    const f = fingers.get(e.pointerId);
    f.x = e.clientX;
    f.y = e.clientY;
    if (pressed && Math.hypot(f.x - pressed.x, f.y - pressed.y) > LONG_PRESS_PX) {
      clearTimeout(pressed.timer);
      pressed = null;
      give();
    }
    if (hold && drawing === e.pointerId) {
      mouse("MouseEvent", "mousemove", f.x, f.y, 1);
      return take(e);
    }
    if (!spent) return hold ? take(e) : undefined;
    take(e);
    if (fingers.size !== 2 || !last) return;
    const now = spread();
    const at = { clientX: now.x, clientY: now.y, screenX: now.x, screenY: now.y, deltaMode: 0 };
    // the wheel carries no place: the view under the fingers is the one the pointer is over
    if (hold) mouse("MouseEvent", "mousemove", now.x, now.y, 0);
    // content follows the fingers: a pixel wheel the other way, and a pinch as ctrl + wheel (out is negative)
    if (now.x !== last.x || now.y !== last.y) send("WheelEvent", "wheel", { ...at, deltaX: last.x - now.x, deltaY: last.y - now.y });
    if (now.d !== last.d) send("WheelEvent", "wheel", { ...at, ctrlKey: true, deltaX: 0, deltaY: (hold ? -100 : -200) * Math.log(now.d / last.d) });
    last = now;
  };
  const up = (e) => {
    if (ours(e) || !fingers.has(e.pointerId)) return;
    fingers.delete(e.pointerId);
    clearTimeout(pressed?.timer);
    pressed = null;
    if (hold) {
      if (held?.id === e.pointerId && e.type === "pointerup") give();
      drop();
      if (drawing === e.pointerId) lift(e.clientX, e.clientY);
      else if (spent && fingers.size === 0 && last) mouse("MouseEvent", "mouseleave", last.x, last.y, 0);
    }
    const mine = spent || hold;
    if (fingers.size === 0) {
      spent = false;
      last = null;
    }
    if (mine) take(e);
  };
  // touch events of a gesture would reach the editor's own touch reading as well: not those either
  const touch = (e) => {
    if (!e.ddcTouch && (hold ? kind === "touch" && e.target === canvas : spent || fingers.size > 1)) take(e);
  };
  // Safari tells a pinch on a trackpad by gesture events and would zoom the page with it
  let scale = 1;
  const gesture = (e) => {
    e.preventDefault?.();
    if (e.type === "gesturechange" && fingers.size === 0 && e.scale > 0 && e.scale !== scale) {
      send("WheelEvent", "wheel", { clientX: e.clientX, clientY: e.clientY, deltaMode: 0, ctrlKey: true, deltaX: 0, deltaY: -200 * Math.log(e.scale / scale) });
    }
    scale = e.type === "gesturechange" ? e.scale : 1;
  };
  const opts = { capture: true, passive: false };
  const on = [["gesturestart", gesture], ["gesturechange", gesture], ["gestureend", gesture], ["pointerdown", down], ["pointermove", move], ["pointerup", up], ["pointercancel", up], ["touchstart", touch], ["touchmove", touch], ["touchend", touch], ["touchcancel", touch]];
  for (const [t, f] of on) target.addEventListener(t, f, opts);
  return () => {
    clearTimeout(pressed?.timer);
    drop();
    for (const [t, f] of on) target.removeEventListener(t, f, opts);
  };
}

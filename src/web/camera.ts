// The photo button on a computer: its file window has no camera, so the button offers the
// browser's camera beside it. Touch devices open the picker directly (iOS has its own menu).
import type { WebActions } from "./init";

const CAMERA_DENIED = "카메라 권한이 필요합니다. 브라우저 설정에서 허용하세요.";
const CAMERA_FAILED = "카메라를 사용할 수 없습니다.";

const CONSTRAINTS: MediaStreamConstraints = {
  video: { width: { ideal: 1920 }, height: { ideal: 1080 } },
  audio: false,
};

function textButton(text: string, onClick: () => void) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = text;
  button.addEventListener("click", onClick);
  return button;
}

export function initCamera(button: HTMLButtonElement, actions: WebActions, openPicker: () => void) {
  const input = document.getElementById("query") as HTMLTextAreaElement;
  const touch = window.matchMedia("(pointer: coarse)");
  // Known before the click: the picker has to open directly in it.
  let hasCamera = false;
  // The overlay on screen, with its stream once permission was given.
  let view: {
    dialog: HTMLDialogElement;
    video: HTMLVideoElement;
    shoot: HTMLButtonElement;
    cancel: HTMLButtonElement;
    stream: MediaStream | null;
  } | null = null;
  // Set while the Escape that closed something is still held.
  let escHeld = false;

  const menu = document.createElement("div");
  menu.id = "web-camera-menu";
  menu.setAttribute("role", "menu");
  menu.hidden = true;
  const items = [
    textButton("카메라로 찍기", () => {
      closeMenu();
      // The overlay gives the focus back to it.
      button.focus();
      openCamera();
    }),
    textButton("사진 고르기", () => {
      closeMenu();
      button.focus();
      openPicker();
    }),
  ];
  for (const item of items) item.setAttribute("role", "menuitem");
  menu.append(...items);
  document.body.appendChild(menu);

  const usesMenu = () =>
    hasCamera && !touch.matches && typeof navigator.mediaDevices?.getUserMedia === "function";

  function mark() {
    if (usesMenu()) {
      button.setAttribute("aria-haspopup", "menu");
      button.setAttribute("aria-expanded", String(!menu.hidden));
    } else {
      menu.hidden = true;
      button.removeAttribute("aria-haspopup");
      button.removeAttribute("aria-expanded");
    }
  }

  function openMenu() {
    const at = button.getBoundingClientRect();
    menu.style.left = `${at.left}px`;
    menu.style.top = `${at.bottom + 2}px`;
    menu.hidden = false;
    mark();
    items[0].focus();
  }

  function closeMenu() {
    menu.hidden = true;
    mark();
  }

  // Every way of closing the overlay ends here.
  function closeCamera() {
    if (!view) return;
    const { dialog, video, stream } = view;
    view = null;
    stream?.getTracks().forEach((track) => track.stop());
    video.srcObject = null;
    dialog.close();
    dialog.remove();
  }

  function takePhoto() {
    if (!view || view.shoot.disabled) return;
    const { video } = view;
    const canvas = document.createElement("canvas");
    canvas.width = video.videoWidth;
    canvas.height = video.videoHeight;
    canvas.getContext("2d")?.drawImage(video, 0, 0);
    closeCamera();
    canvas.toBlob(
      (blob) => {
        if (blob) actions.addFiles([new File([blob], "사진.jpg", { type: "image/jpeg" })]);
        else actions.showError(CAMERA_FAILED);
      },
      "image/jpeg",
      0.92,
    );
    input.focus();
  }

  function openCamera() {
    closeCamera();
    const dialog = document.createElement("dialog");
    dialog.id = "web-camera-overlay";
    dialog.setAttribute("aria-label", "카메라로 찍기");
    dialog.tabIndex = -1;
    const video = document.createElement("video");
    video.muted = true;
    video.autoplay = true;
    video.playsInline = true;
    const shoot = textButton("찍기", takePhoto);
    shoot.disabled = true;
    const cancel = textButton("취소", closeCamera);
    const buttons = document.createElement("div");
    buttons.className = "web-camera-actions";
    buttons.append(shoot, cancel);
    dialog.append(video, buttons);
    const opened: NonNullable<typeof view> = { dialog, video, shoot, cancel, stream: null };
    view = opened;
    video.addEventListener("loadeddata", () => {
      if (view !== opened || video.videoWidth === 0) return;
      shoot.disabled = false;
      if (document.activeElement === dialog) shoot.focus();
    });
    // Closed by the browser itself.
    dialog.addEventListener("close", () => {
      if (view === opened) closeCamera();
    });
    document.body.appendChild(dialog);
    dialog.showModal();
    // The focus waits here for the first frame, so that an early Enter does not cancel.
    dialog.focus();
    navigator.mediaDevices.getUserMedia(CONSTRAINTS).then(
      (stream) => {
        // Permission given after the overlay was closed.
        if (view !== opened) {
          stream.getTracks().forEach((track) => track.stop());
          return;
        }
        opened.stream = stream;
        video.srcObject = stream;
        video.play().catch(() => {});
      },
      (e) => {
        if (view !== opened) return;
        closeCamera();
        const denied = (e as { name?: string } | null)?.name === "NotAllowedError";
        actions.showError(denied ? CAMERA_DENIED : CAMERA_FAILED);
      },
    );
  }

  button.addEventListener("click", () => {
    if (!usesMenu()) openPicker();
    else if (menu.hidden) openMenu();
    else closeMenu();
  });

  // A click elsewhere closes the menu and does what it would do anyway.
  window.addEventListener(
    "click",
    (e) => {
      const target = e.target as Node;
      if (!menu.hidden && !menu.contains(target) && !button.contains(target)) closeMenu();
    },
    true,
  );

  // Before the app's shortcuts (capture), which must not see the keys handled here.
  window.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Escape" && e.repeat && escHeld) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (view) {
        e.stopPropagation();
        if (e.key === "Escape") {
          e.preventDefault();
          escHeld = true;
          closeCamera();
        } else if (e.key === "Enter") {
          // Enter on the cancel button presses it; anywhere else it takes the photo.
          if (document.activeElement === view.cancel && !e.repeat) return;
          e.preventDefault();
          if (!e.repeat) takePhoto();
        } else if (e.key === "F5") {
          e.preventDefault();
        }
        return;
      }
      if (menu.hidden) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        escHeld = true;
        closeMenu();
        button.focus();
      } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
        e.preventDefault();
        e.stopPropagation();
        const at = items.indexOf(document.activeElement as HTMLButtonElement);
        const step = e.key === "ArrowDown" ? 1 : -1;
        const next = at < 0 ? 0 : (at + step + items.length) % items.length;
        items[next].focus();
      }
    },
    true,
  );
  window.addEventListener(
    "keyup",
    (e) => {
      if (e.key === "Escape") escHeld = false;
      // The history shortcut also listens to the key's release.
      if (view) e.stopPropagation();
    },
    true,
  );

  window.addEventListener("pagehide", () => {
    closeMenu();
    closeCamera();
  });

  async function findCamera() {
    try {
      const devices = await navigator.mediaDevices.enumerateDevices();
      hasCamera = devices.some((d) => d.kind === "videoinput");
    } catch {
      hasCamera = false;
    }
    mark();
  }
  void findCamera();
  navigator.mediaDevices?.addEventListener?.("devicechange", findCamera);
  touch.addEventListener("change", mark);
}

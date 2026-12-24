// Web replacement for "@tauri-apps/plugin-opener".
// No await before window.open: it must run within the click.
export async function openUrl(url: string): Promise<void> {
  if (!/^https?:\/\//i.test(url)) return;
  window.open(url, "_blank", "noopener,noreferrer");
}

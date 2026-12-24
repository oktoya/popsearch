// Web replacement for "@tauri-apps/plugin-dialog": the browser download needs no dialog.
export async function save(options?: { defaultPath?: string }): Promise<string | null> {
  return options?.defaultPath ?? null;
}

import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isMacPlatform } from "../lib/platform";
import { isTauriRuntime } from "../lib/tauriRuntime";
import ConfirmDialog from "./ConfirmDialog";

/**
 * Opened straight from the DMG or the Downloads folder, TieZ runs from a
 * temporary copy: launch at login and updates do not work there. Ask the user
 * to drag it into Applications first. `onSettled` fires once nothing is left
 * to show, so other startup prompts wait their turn.
 */
export default function MacInstallLocationPrompt({ ready, theme, t, onSettled }: {
  ready: boolean;
  theme: string;
  t: (key: string) => string;
  onSettled: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!ready) return;
    if (!isTauriRuntime() || !isMacPlatform()) {
      onSettled();
      return;
    }
    let alive = true;
    void invoke<boolean>("is_running_from_temporary_location")
      .then(temporary => {
        if (!alive) return;
        if (temporary) setOpen(true);
        else onSettled();
      })
      .catch(error => {
        console.error(error);
        if (alive) onSettled();
      });
    return () => { alive = false; };
  }, [ready, onSettled]);

  const close = () => {
    setOpen(false);
    onSettled();
  };

  const openApplications = () => {
    setBusy(true);
    void invoke("open_applications_folder_and_quit").catch(error => {
      console.error(error);
      setBusy(false);
    });
  };

  return <ConfirmDialog
    open={open}
    title={t("install_location_title")}
    message={t("install_location_prompt")}
    theme={theme}
    busy={busy}
    confirmLabel={t("install_location_open")}
    cancelLabel={t("install_location_later")}
    onConfirm={openApplications}
    onClose={close}
  />;
}

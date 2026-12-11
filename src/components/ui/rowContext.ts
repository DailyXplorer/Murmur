import { createContext } from "react";

/**
 * True inside a settings row (`SettingContainer`). A row is one of many on a
 * page, so its button is Astryx's quiet `secondary` one; the filled accent
 * button is kept for the one action that moves a flow on (a dialog's
 * confirm, an onboarding step, a page action) and for a button that opens a
 * deletion, which asks for `variant="default"` itself.
 */
export const InSettingsRow = createContext(false);

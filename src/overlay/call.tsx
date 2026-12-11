// First: shims for an older WebKit, installed while this module loads.
import "@/lib/compat";
import CallPromptOverlay from "./CallPromptOverlay";
import { mountOverlay } from "./mount";

mountOverlay(<CallPromptOverlay />);

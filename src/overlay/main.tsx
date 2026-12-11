// First: shims for an older WebKit, installed while this module loads.
import "@/lib/compat";
import RecordingOverlay from "./RecordingOverlay";
import { mountOverlay } from "./mount";

mountOverlay(<RecordingOverlay />);

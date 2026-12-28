// The kit showcase for development; `vite build` takes index.html only, so it never ships.
import { mount } from "svelte";
import Kit from "./Kit.svelte";
import { initLang } from "../lib/i18n";
import { initTheme } from "../lib/prefs/prefs";
import "../styles/tokens.css";

initTheme();
initLang();
mount(Kit, { target: document.getElementById("kit")! });

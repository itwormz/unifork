import { mount } from "svelte";
import App from "./App.svelte";
import { initLang } from "./lib/i18n";
import { initTheme } from "./lib/prefs/prefs";
import "./styles/tokens.css";

initTheme();
initLang();
mount(App, { target: document.getElementById("app")! });

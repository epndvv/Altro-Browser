import { render } from "preact";
import { App } from "./app/App";
import { isDesktop } from "./ipc/bridge";
import "./styles/tokens.css";
import "./styles/global.css";
import "./styles/app.css";
import "./styles/design-system.css";

document.documentElement.dataset.desktop = String(isDesktop);
render(<App />, document.getElementById("app")!);

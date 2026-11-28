import { render } from "@solidjs/web";
import { App } from "./app/App";
import "./styles/base.css";
import "./components/components.css";
import "./styles/shell.css";

const root = document.getElementById("root");
if (!root) throw new Error("Missing app mount point");
render(() => <App />, root);

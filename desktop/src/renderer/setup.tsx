import { createRoot } from "react-dom/client";

const container = document.getElementById("root");

if (container !== null) {
    createRoot(container).render(<main id="setup-root" data-setup-root="true" />);
}

import { chatClient } from "./clearer-chats-fixture";
import "@/styles.css";
import { createRoot } from "react-dom/client";
import { App } from "@/app/App";
import { MotionProvider } from "@/components/ui/motion";
import { ChatClientContext } from "@/features/chats/client";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import { installWidthQueries } from "@/lib/width-queries";

installWidthQueries(document.body);
createRoot(document.getElementById("root")!).render(
  <MotionProvider>
    <DraftRecoveryProvider>
      <ChatClientContext value={chatClient}>
        <App />
      </ChatClientContext>
    </DraftRecoveryProvider>
  </MotionProvider>,
);

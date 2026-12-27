import { useState } from "react";
import { Coffee, ExternalLink, Star } from "@/features/settings/icons";
import { workspaceClient } from "@/lib/api/workspace";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { Button } from "@/components/ui/button";
import { CardFooter } from "@/components/ui/card";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconTile } from "@/components/ui/icon-tile";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import { BUY_ME_A_COFFEE_URL, REPOSITORY_URL } from "@/lib/support-links";
import "@/features/settings/pages/support-cards.css";

/**
 * Two plain ways to help ticketd, each opening the browser. Nothing is
 * tracked, and nothing nags. The Buy me a coffee card shows only once the
 * maintainer's page is known.
 */
export function SupportCards({
  coffeeUrl = BUY_ME_A_COFFEE_URL,
}: {
  coffeeUrl?: string | null;
}) {
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const open = (url: string, what: string) => {
    setFailure(null);
    workspaceClient
      .openLink(url)
      .catch((reason: unknown) =>
        setFailure(describeFailure(reason, `open ${what}`)),
      );
  };
  return (
    <SettingsSection title="Support ticketd">
      <div className="support-cards">
        <div className="settings-list support-card" data-kind="star">
          <div className="support-card-main">
            <IconTile>
              <Star size={16} aria-hidden="true" />
            </IconTile>
            <p>Helps other people find ticketd.</p>
          </div>
          <CardFooter
            trailing={
              <Button
                variant="outline"
                size="compact"
                onClick={() => open(REPOSITORY_URL, "the repository")}
              >
                Star on GitHub
                <ExternalLink aria-hidden="true" />
              </Button>
            }
          />
        </div>
        {coffeeUrl ? (
          <div className="settings-list support-card" data-kind="coffee">
            <div className="support-card-main">
              <IconTile>
                <Coffee size={16} aria-hidden="true" />
              </IconTile>
              <p>Helps one maintainer keep ticketd going.</p>
            </div>
            <CardFooter
              trailing={
                <Button
                  variant="outline"
                  size="compact"
                  onClick={() => open(coffeeUrl, "the Buy me a coffee page")}
                >
                  Buy me a coffee
                  <ExternalLink aria-hidden="true" />
                </Button>
              }
            />
          </div>
        ) : null}
      </div>
      {failure ? (
        <FailureAlert size="compact" failure={failure} className="mt-3" />
      ) : null}
    </SettingsSection>
  );
}

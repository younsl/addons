import type { ReactNode } from "react";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useDateTime, useTranslation } from "@/lib/i18n";

import type { User } from "@/services/v1/openapi-types";

export function UserStatusHelp({ user, children }: { user: User; children: ReactNode }) {
  const { t } = useTranslation();
  const fmtDate = useDateTime();
  const help = user.disabled
    ? t("user.status-help-disabled")
    : user.lock_reason === "inactivity"
      ? t("user.status-help-expired")
      : user.locked
        ? t("user.status-help-locked")
        : t("user.status-help-active");

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <span
            tabIndex={0}
            className="cursor-help underline decoration-dotted underline-offset-2"
            data-testid="help-user-status"
          />
        }
      >
        {children}
      </TooltipTrigger>
      <TooltipContent>
        {help}
        {user.expires_at &&
          ` ${t("user.status-help-expires").replace("{date}", fmtDate(user.expires_at))}`}
      </TooltipContent>
    </Tooltip>
  );
}

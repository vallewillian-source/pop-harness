import type { ReactNode } from "react";
import type { PhoneCountry } from "../../../contacts/phoneCountries";

export type TargetPickerStatus = "ready" | "loading" | "error";

export type TargetPickerAvatarTone = "plain" | "member";

export type TargetPickerIconName =
    | "building"
    | "chat"
    | "globe"
    | "phone"
    | "plus"
    | "user"
    | "users";

export interface TargetPickerOption {
    readonly id: string;
    readonly label: string;
    readonly description?: string;
    readonly icon?: TargetPickerIconName;
    readonly avatarTone?: TargetPickerAvatarTone;
    readonly selected?: boolean;
}

export interface TargetPickerSection {
    readonly id: string;
    readonly label: string;
    readonly options: readonly TargetPickerOption[];
}

export interface TargetPickerPhoneChoice {
    readonly e164: string;
    readonly display: string;
    readonly country: PhoneCountry;
    readonly nationalDigits: string;
}

export type TargetPickerChoice =
    | {
          readonly kind: "option";
          readonly option: TargetPickerOption;
          readonly sectionId: string;
      }
    | { readonly kind: "phone"; readonly phone: TargetPickerPhoneChoice }
    | { readonly kind: "new-number" };

export interface TargetPickerLabels {
    readonly placeholder: string;
    readonly useNewNumber: string;
    readonly useNewNumberHint: string;
    readonly usePhone: (phone: string) => string;
    readonly phoneQueryHint: string;
    readonly resultsCount: (count: number) => string;
    readonly loading: string;
    readonly loadMore: string;
    readonly emptyTitle: string;
    readonly emptyBody: string;
    readonly emptyAction: string;
    readonly errorTitle: string;
    readonly errorBody: string;
    readonly errorRetry: string;
}

export interface TargetPickerProps {
    readonly label: string;
    readonly labelInfo?: ReactNode;
    readonly hint?: string;
    readonly sections: readonly TargetPickerSection[];
    readonly labels: TargetPickerLabels;
    readonly query?: string;
    readonly defaultQuery?: string;
    readonly onQueryChange?: (query: string) => void;
    readonly status?: TargetPickerStatus;
    readonly hasMore?: boolean;
    readonly loadingMore?: boolean;
    readonly onLoadMore?: () => void;
    readonly onRetry?: () => void;
    readonly allowNewNumber?: boolean;
    readonly phoneCountry?: PhoneCountry;
    readonly disabled?: boolean;
    readonly disabledReason?: string;
    readonly open?: boolean;
    readonly defaultOpen?: boolean;
    readonly onOpenChange?: (open: boolean) => void;
    readonly onSelect: (choice: TargetPickerChoice) => void;
    readonly autoFocus?: boolean;
    readonly className?: string;
}

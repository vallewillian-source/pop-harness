export const directoryTeam = {
    sectionTitle: "Invite from the directory",
    sectionHint:
        "Search the organization directory and invite one person at a time to this department.",
    searchLabel: "Search people in the directory",
    searchPlaceholder: "Search by name or e-mail",
    clearSearch: "Clear search",
    listLabel: "People in the directory",
    count: "{shown} of {total} people",
    loading: "Loading the directory",
    emptyTitle: "No person to invite",
    emptyBody:
        "The directory has no active person to invite to this department. A person needs an account in the organization.",
    searchEmptyTitle: "No person matches this search",
    searchEmptyBody: "Try another name or e-mail.",
    errorTitle: "Could not load the directory",
    errorRetry: "Try again",
    deniedTitle: "Only a manager invites people",
    deniedBody:
        "Your role in this organization cannot invite people to a department. Ask a manager to do it.",
    directoryDeniedTitle: "The directory denied access",
    directoryDeniedBody:
        "Your account does not have permission to read the organization directory.",
    memberReason: "Already in this department",
    invitedReason: "Invitation pending",
    invite: "Invite to department",
    confirmTitle: "Invite {name} to this department?",
    confirmBody:
        "The person receives an invitation to this department. Only one invitation is sent at a time.",
    confirm: "Send invitation",
    cancel: "Cancel",
    close: "Close",
    successTitle: "Invitation sent",
    successBody: "The invitation to {name} is pending in this department.",
    inviteErrorTitle: "Could not send the invitation",
    unexpectedError: "The request could not be completed.",
} as const satisfies Record<string, string>;

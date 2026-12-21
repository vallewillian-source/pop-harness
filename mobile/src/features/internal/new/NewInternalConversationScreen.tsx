import { useMemo, useState } from "react";
import { View } from "react-native";
import { actorLabel } from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { IconCheck, IconSearch } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import {
    AppText,
    Avatar,
    Button,
    ListRow,
    Screen,
    Surface,
    Tag,
    TextField,
    UnderlineTabs,
} from "../../../ui";
import { useInternalInbox } from "../InternalInboxProvider";
import { filterMemberCandidates, groupMembersByDepartment } from "./memberGroups";

type NewConversationType = "direct" | "group";

type MemberOptionProps = {
    actorId: string;
    label: string;
    selected: boolean;
    multiple: boolean;
    disabled: boolean;
    showDivider: boolean;
    onPress: () => void;
};

function MemberOption({
    actorId,
    label,
    selected,
    multiple,
    disabled,
    showDivider,
    onPress,
}: MemberOptionProps) {
    const { tokens } = useTheme();
    return (
        <ListRow
            testID={`internal-new-member-${actorId}`}
            title={label}
            selected={selected}
            disabled={disabled}
            showDivider={showDivider}
            onPress={onPress}
            leading={<Avatar name={label} size={34} />}
            trailing={
                <View
                    testID={`internal-new-member-check-${actorId}`}
                    style={{
                        width: 22,
                        height: 22,
                        borderRadius: multiple ? 4 : 11,
                        borderWidth: 2,
                        borderColor: selected ? tokens.popAccent : tokens.popLineStrong,
                        backgroundColor: selected ? tokens.popAccent : "transparent",
                        alignItems: "center",
                        justifyContent: "center",
                    }}
                >
                    {selected ? <IconCheck size={12} color={tokens.popAccentText} /> : null}
                </View>
            }
        />
    );
}

export function NewInternalConversationScreen() {
    const { translate } = useI18n();
    const inbox = useInternalInbox();
    const [type, setType] = useState<NewConversationType>("direct");
    const [name, setName] = useState("");
    const [search, setSearch] = useState("");
    const [selected, setSelected] = useState<string[]>([]);
    const [attempted, setAttempted] = useState(false);

    const filtered = useMemo(
        () =>
            filterMemberCandidates(
                inbox.newCandidates,
                inbox.names,
                search,
                inbox.memberDepartments,
                inbox.departmentNames,
            ),
        [
            inbox.newCandidates,
            inbox.names,
            search,
            inbox.memberDepartments,
            inbox.departmentNames,
        ],
    );
    const groups = useMemo(
        () =>
            groupMembersByDepartment(
                filtered,
                inbox.memberDepartments,
                inbox.departmentNames,
            ),
        [filtered, inbox.memberDepartments, inbox.departmentNames],
    );

    const group = type === "group";
    const invalidName = group && name.trim() === "";
    const invalidMembers = selected.length === 0;
    const showNameError = attempted && invalidName;
    const showMembersError = attempted && invalidMembers;

    const changeType = (next: string) => {
        if (next !== "direct" && next !== "group") return;
        setType(next);
        setAttempted(false);
        if (next === "direct") setSelected((previous) => previous.slice(0, 1));
    };

    const toggle = (actorId: string) => {
        if (inbox.creating) return;
        if (group) {
            setSelected((previous) =>
                previous.includes(actorId)
                    ? previous.filter((known) => known !== actorId)
                    : [...previous, actorId],
            );
            return;
        }
        setSelected([actorId]);
    };

    const submit = () => {
        if (inbox.creating || !inbox.canWrite) return;
        setAttempted(true);
        if (invalidMembers || invalidName) return;
        inbox.startConversation({
            type,
            title: group ? name.trim() : null,
            participantIds: selected,
        });
    };

    const footer = (
        <Button
            testID="internal-new-start"
            variant="primary"
            size="md"
            fullWidth
            loading={inbox.creating}
            disabled={inbox.creating || !inbox.canWrite}
            onPress={submit}
        >
            {translate("internal.startConversation")}
        </Button>
    );

    return (
        <Screen
            testID="internal-new-screen"
            title={translate("internal.modalTitle")}
            onBack={inbox.backToList}
            backLabel={translate("internal.backToList")}
            footer={footer}
        >
            <UnderlineTabs
                testID="internal-new-type"
                label={translate("internal.typeLabel")}
                value={type}
                onChange={changeType}
                tabs={[
                    { id: "direct", label: translate("internal.typeDirect") },
                    { id: "group", label: translate("internal.typeGroup") },
                ]}
            />

            {inbox.canWrite ? null : (
                <AppText testID="internal-new-read-only" variant="bodySm" tone="muted">
                    {translate("internal.readOnly")}
                </AppText>
            )}

            {group ? (
                <TextField
                    testID="internal-new-group-name"
                    label={translate("internal.groupNameLabel")}
                    value={name}
                    onChangeText={setName}
                    placeholder={translate("internal.groupNamePlaceholder")}
                    maxLength={120}
                    required
                    error={showNameError ? translate("internal.groupNameRequired") : undefined}
                />
            ) : null}

            <View style={{ gap: spacing.md }}>
                <AppText variant="labelCaps" tone="secondary">
                    {translate("internal.selectMembersLabel")}
                </AppText>
                <TextField
                    testID="internal-new-search"
                    label={translate("internal.searchLabel")}
                    value={search}
                    onChangeText={setSearch}
                    placeholder={translate("internal.searchPlaceholder")}
                    leftIcon={<IconSearch size={16} />}
                    autoCapitalize="none"
                />
                {showMembersError ? (
                    <View role="alert" accessibilityLiveRegion="polite">
                        <AppText
                            testID="internal-new-members-error"
                            variant="bodySm"
                            tone="danger"
                        >
                            {group
                                ? translate("internal.membersRequired")
                                : translate("internal.memberRequiredDirect")}
                        </AppText>
                    </View>
                ) : null}
                {filtered.length === 0 ? (
                    <AppText testID="internal-new-members-empty" variant="bodySm" tone="muted">
                        {translate("internal.membersEmpty")}
                    </AppText>
                ) : (
                    groups.map((memberGroup) => (
                        <View
                            key={memberGroup.departmentId ?? "none"}
                            testID={
                                memberGroup.departmentId === null
                                    ? "internal-new-department-none"
                                    : `internal-new-department-${memberGroup.departmentId}`
                            }
                            style={{ gap: spacing.sm }}
                        >
                            {memberGroup.departmentName === "" ? null : (
                                <AppText
                                    testID={`internal-new-department-name-${memberGroup.departmentId ?? "none"}`}
                                    variant="labelCaps"
                                    tone="muted"
                                >
                                    {memberGroup.departmentName}
                                </AppText>
                            )}
                            <Surface
                                tone="card"
                                rounded="card"
                                padding="none"
                                style={{ overflow: "hidden" }}
                            >
                                {memberGroup.actors.map((actorId, index) => (
                                    <MemberOption
                                        key={actorId}
                                        actorId={actorId}
                                        label={actorLabel(actorId, inbox.names)}
                                        selected={selected.includes(actorId)}
                                        multiple={group}
                                        disabled={inbox.creating}
                                        showDivider={index < memberGroup.actors.length - 1}
                                        onPress={() => toggle(actorId)}
                                    />
                                ))}
                            </Surface>
                        </View>
                    ))
                )}
                {selected.length > 0 ? (
                    <Tag testID="internal-new-selected-count" tier="quiet">
                        {translate("internal.membersSelectedCount", { count: selected.length })}
                    </Tag>
                ) : null}
            </View>

            {inbox.createError === null ? null : (
                <View role="alert" accessibilityLiveRegion="polite">
                    <AppText testID="internal-new-error" variant="bodySm" tone="danger">
                        {inbox.createError}
                    </AppText>
                </View>
            )}
        </Screen>
    );
}

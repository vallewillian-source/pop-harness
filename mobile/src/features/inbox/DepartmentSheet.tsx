import { View } from "react-native";
import type { DepartmentCount } from "@console/api/inbox";
import type { Department } from "@console/api/structure";
import { useI18n } from "../../i18n";
import { IconCheck, IconUsers } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Badge, DepartmentSeal, ListRow, Sheet } from "../../ui";

export type DepartmentSheetProps = {
    visible: boolean;
    onClose: () => void;
    departments: readonly Department[];
    counts: Readonly<Record<string, DepartmentCount>>;
    selected: string;
    onSelect: (departmentId: string) => void;
};

function DepartmentCounter({
    departmentId,
    count,
}: {
    departmentId: string;
    count: DepartmentCount | undefined;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    if (count === undefined) return null;
    if (count.waiting > 0) {
        return (
            <Badge
                testID={`department-count-${departmentId}`}
                count={count.waiting}
                tone="accent"
                accessibilityLabel={`${t("inbox.ownerQueueTag")} ${count.waiting}`}
            />
        );
    }
    if (count.unread > 0) {
        return (
            <Badge
                testID={`department-count-${departmentId}`}
                count={count.unread}
                tone="neutral"
                accessibilityLabel={t("navigation.unreadCount", { count: count.unread })}
            />
        );
    }
    if (count.open > 0) {
        return (
            <Badge
                testID={`department-count-${departmentId}`}
                count={count.open}
                tone="neutral"
                accessibilityLabel={String(count.open)}
            />
        );
    }
    if (count.activity) {
        return (
            <View testID={`department-activity-${departmentId}`}>
                <Badge dot tone="accent" />
            </View>
        );
    }
    return null;
}

export function DepartmentSheet({
    visible,
    onClose,
    departments,
    counts,
    selected,
    onSelect,
}: DepartmentSheetProps) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const sorted = [...departments].sort((left, right) => left.name.localeCompare(right.name));
    const select = (departmentId: string) => {
        onSelect(departmentId);
        onClose();
    };
    return (
        <Sheet
            visible={visible}
            onClose={onClose}
            title={t("inbox.departmentsTitle")}
            closeLabel={t("inbox.closeDepartments")}
            testID="inbox-department-sheet"
        >
            <View style={{ gap: spacing.xs }}>
                <ListRow
                    testID="department-option-all"
                    title={t("inbox.allDepartments")}
                    leading={
                        <View
                            style={{
                                width: 28,
                                height: 28,
                                alignItems: "center",
                                justifyContent: "center",
                                borderRadius: radii.avatarSm,
                                backgroundColor: tokens.popSurfaceHover,
                            }}
                        >
                            <IconUsers size={15} color={tokens.popTextSecondary} />
                        </View>
                    }
                    trailing={
                        selected === "all" ? (
                            <IconCheck size={16} color={tokens.pophAccentInk} />
                        ) : undefined
                    }
                    selected={selected === "all"}
                    showDivider={sorted.length > 0}
                    onPress={() => select("all")}
                />
                {sorted.map((department, index) => {
                    const active = selected === department.id;
                    return (
                        <ListRow
                            key={department.id}
                            testID={`department-option-${department.id}`}
                            title={department.name}
                            leading={
                                <DepartmentSeal
                                    testID={`department-seal-${department.id}`}
                                    id={department.id}
                                    name={department.name}
                                    size={28}
                                    decorative
                                />
                            }
                            trailing={
                                <View
                                    style={{
                                        flexDirection: "row",
                                        alignItems: "center",
                                        gap: spacing.sm,
                                    }}
                                >
                                    <DepartmentCounter
                                        departmentId={department.id}
                                        count={counts[department.id]}
                                    />
                                    {active ? (
                                        <IconCheck size={16} color={tokens.pophAccentInk} />
                                    ) : null}
                                </View>
                            }
                            selected={active}
                            showDivider={index < sorted.length - 1}
                            onPress={() => select(department.id)}
                        />
                    );
                })}
            </View>
            {sorted.length === 0 ? (
                <AppText variant="bodySm" tone="muted">
                    {t("inbox.allDepartments")}
                </AppText>
            ) : null}
        </Sheet>
    );
}

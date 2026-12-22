import { useLocalSearchParams } from "expo-router";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Image, View } from "react-native";
import { ThemeProvider, useTheme } from "../../src/theme";
import {
    IconAlertTriangle,
    IconBell,
    IconCheck,
    IconClose,
    IconRefresh,
    IconSearch,
    IconSend,
    IconTrash,
} from "../../src/icons";
import {
    AppText,
    Avatar,
    Badge,
    Button,
    Card,
    DepartmentSeal,
    EmptyState,
    IconButton,
    ListRow,
    PasswordField,
    Screen,
    SelectionMark,
    Sheet,
    Skeleton,
    Surface,
    Tag,
    TextField,
    Toast,
    UnderlineTabs,
} from "../../src/ui";

function resolveAssetUri(value: unknown): string {
    if (typeof value === "string") return value;
    if (value !== null && typeof value === "object" && "uri" in value) {
        const uri = (value as { uri?: unknown }).uri;
        return typeof uri === "string" ? uri : "";
    }
    if (typeof value === "number") {
        const resolver = (Image as unknown as {
            resolveAssetSource?: (id: number) => { uri?: string } | null;
        }).resolveAssetSource;
        const resolved = resolver?.(value);
        return resolved?.uri ?? "";
    }
    return "";
}

const avatarAsset: unknown = require("../../assets/popbot-avatar.png");
const avatarUri = resolveAssetUri(avatarAsset);

function Section({ title, children }: { title: string; children: ReactNode }) {
    const { spacing, tokens } = useTheme();
    return (
        <View
            style={{
                gap: spacing.lg,
                paddingBottom: spacing.xl,
                borderBottomWidth: 1,
                borderBottomColor: tokens.popLine,
            }}
        >
            <AppText variant="titleMd" tone="primary" accessibilityRole="header">
                {title}
            </AppText>
            {children}
        </View>
    );
}

function Row({ children }: { children: ReactNode }) {
    const { spacing } = useTheme();
    return (
        <View
            style={{
                flexDirection: "row",
                flexWrap: "wrap",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            {children}
        </View>
    );
}

function Stack({ children }: { children: ReactNode }) {
    const { spacing } = useTheme();
    return <View style={{ gap: spacing.lg }}>{children}</View>;
}

function PrimitivesGallery() {
    const { mode, setTheme, tokens, spacing } = useTheme();
    const params = useLocalSearchParams<{ theme?: string }>();
    const appliedParam = useRef(false);
    const [tab, setTab] = useState("queue");
    const [email, setEmail] = useState("ana@example.com");
    const [password, setPassword] = useState("secret");
    const [sheetOpen, setSheetOpen] = useState(false);
    const [selectedRow, setSelectedRow] = useState("maria");

    useEffect(() => {
        if (appliedParam.current) return;
        if (params.theme === "dark" || params.theme === "light") {
            appliedParam.current = true;
            if (params.theme !== mode) setTheme(params.theme);
        }
    }, [mode, params.theme, setTheme]);

    return (
        <Screen
            testID="gallery"
            eyebrow="Dev gallery"
            title="UI primitives"
            description="Every primitive in the current theme, one column at a time."
            headerRight={
                <Button
                    testID="theme-toggle"
                    variant="subtle"
                    size="sm"
                    onPress={() => setTheme(mode === "dark" ? "light" : "dark")}
                >
                    {mode === "dark" ? "Light theme" : "Dark theme"}
                </Button>
            }
        >
            <Section title="Theme">
                <Row>
                    <Tag tone="info">{mode === "dark" ? "Dark" : "Light"}</Tag>
                    <Tag tier="quiet">Tokens only</Tag>
                    <Tag tier="strong">44px targets</Tag>
                    <Tag tier="default">4px tags</Tag>
                </Row>
            </Section>

            <Section title="AppText">
                <Stack>
                    <AppText variant="displaySm">Display small</AppText>
                    <AppText variant="titleMd">Title medium</AppText>
                    <AppText variant="bodyMd">Body medium text for messages and descriptions.</AppText>
                    <AppText variant="bodySm" tone="secondary">
                        Body small text for metadata and hints.
                    </AppText>
                    <AppText variant="labelMd">Label medium</AppText>
                    <AppText variant="labelCaps" tone="muted">
                        Label caps
                    </AppText>
                    <AppText variant="eyebrow" tone="muted">
                        Eyebrow
                    </AppText>
                    <AppText variant="monoBody">10:42</AppText>
                    <Row>
                        <AppText tone="primary">Primary</AppText>
                        <AppText tone="secondary">Secondary</AppText>
                        <AppText tone="muted">Muted</AppText>
                        <AppText tone="accentInk">Accent ink</AppText>
                        <AppText tone="danger">Danger</AppText>
                        <AppText tone="success">Success</AppText>
                        <AppText tone="info">Info</AppText>
                    </Row>
                </Stack>
            </Section>

            <Section title="Button">
                <Stack>
                    <Row>
                        <Button variant="primary">Primary</Button>
                        <Button variant="secondary">Secondary</Button>
                        <Button variant="subtle">Subtle</Button>
                        <Button variant="danger">Delete</Button>
                        <Button variant="ghost">Ghost</Button>
                    </Row>
                    <Row>
                        <Button variant="primary" size="sm" icon={<IconSend size={16} />}>
                            Send
                        </Button>
                        <Button variant="secondary" size="sm" loading>
                            Saving
                        </Button>
                        <Button
                            variant="secondary"
                            disabled
                            disabledReason="Fill the message first"
                        >
                            Send
                        </Button>
                    </Row>
                    <Button variant="primary" fullWidth>
                        Full width primary
                    </Button>
                </Stack>
            </Section>

            <Section title="IconButton">
                <Row>
                    <IconButton label="Search" variant="subtle" onPress={() => undefined}>
                        <IconSearch size={18} />
                    </IconButton>
                    <IconButton label="Refresh" variant="subtle" onPress={() => undefined}>
                        <IconRefresh size={18} />
                    </IconButton>
                    <IconButton label="Delete" variant="danger" onPress={() => undefined}>
                        <IconTrash size={18} />
                    </IconButton>
                    <IconButton label="Close" variant="ghost" onPress={() => undefined}>
                        <IconClose size={18} />
                    </IconButton>
                    <IconButton label="Loading" variant="subtle" loading onPress={() => undefined}>
                        <IconBell size={18} />
                    </IconButton>
                    <IconButton label="Disabled" variant="subtle" disabled onPress={() => undefined}>
                        <IconCheck size={18} />
                    </IconButton>
                </Row>
            </Section>

            <Section title="Tag and Badge">
                <Stack>
                    <Row>
                        <Tag tier="strong">Owner</Tag>
                        <Tag tier="default">Agent</Tag>
                        <Tag tier="quiet">Label</Tag>
                        <Tag tone="accent">Waiting</Tag>
                        <Tag tone="info">Invite</Tag>
                        <Tag tone="success">Done</Tag>
                        <Tag tone="danger">Failed</Tag>
                    </Row>
                    <Row>
                        <Badge count={3} />
                        <Badge count={12} tone="neutral" />
                        <Badge count={130} max={99} tone="accent" />
                        <Badge count={4} tone="danger" />
                        <Badge dot tone="success" label="Online" />
                        <Badge dot tone="danger" label="Offline" />
                        <Badge dot tone="accent" label="Waiting" />
                        <Badge dot tone="info" label="Syncing" />
                    </Row>
                </Stack>
            </Section>

            <Section title="SelectionMark">
                <Row>
                    <SelectionMark testID="selection-unchecked" checked={false} />
                    <SelectionMark testID="selection-checked" checked />
                    <SelectionMark testID="selection-round-unchecked" checked={false} shape="round" />
                    <SelectionMark testID="selection-round-checked" checked shape="round" />
                </Row>
            </Section>

            <Section title="Avatar and DepartmentSeal">
                <Row>
                    <Avatar name="Maria Silva" size={32} />
                    <Avatar name="Ana Souza" size={36} ringColor={tokens.popIdentityAgents} />
                    <Avatar name="Pedro Lima" size={48} status="active" />
                    <Avatar
                        name="Harness Bot"
                        size={40}
                        imageSource={avatarUri === "" ? undefined : { uri: avatarUri }}
                    />
                    <DepartmentSeal id="d" name="Reception" size={24} />
                    <DepartmentSeal id="a" name="Sales" size={24} />
                    <DepartmentSeal id="b" name="Finance" size={24} />
                    <DepartmentSeal id="c" name="Support" size={28} />
                </Row>
            </Section>

            <Section title="Surface">
                <Row>
                    {(
                        [
                            ["canvas", "Canvas"],
                            ["panel", "Panel"],
                            ["card", "Card"],
                            ["raised", "Raised"],
                            ["glass", "Glass"],
                            ["info", "Info"],
                            ["success", "Success"],
                            ["warn", "Warn"],
                            ["danger", "Danger"],
                        ] as const
                    ).map(([tone, label]) => (
                        <Surface key={tone} tone={tone} rounded="control" padding="md">
                            <AppText variant="labelCaps" tone="secondary">
                                {label}
                            </AppText>
                        </Surface>
                    ))}
                </Row>
            </Section>

            <Section title="Plane controls">
                <Stack>
                    <View testID="plane-background" style={{ gap: spacing.lg, padding: spacing.md }}>
                        <TextField
                            testID="plane-background-field"
                            label="Field on background"
                            value="Background plane"
                            onChangeText={() => undefined}
                        />
                        <Row>
                            <Button testID="plane-background-button" variant="subtle">
                                Subtle on background
                            </Button>
                            <IconButton
                                testID="plane-background-icon"
                                label="Search on background"
                                variant="subtle"
                                onPress={() => undefined}
                            >
                                <IconSearch size={18} />
                            </IconButton>
                        </Row>
                    </View>
                    <Surface testID="plane-panel" tone="panel" rounded="card" padding="md">
                        <Stack>
                            <TextField
                                testID="plane-panel-field"
                                label="Field on panel"
                                value="Panel plane"
                                onChangeText={() => undefined}
                            />
                            <Row>
                                <Button testID="plane-panel-button" variant="subtle">
                                    Subtle on panel
                                </Button>
                                <IconButton
                                    testID="plane-panel-icon"
                                    label="Search on panel"
                                    variant="subtle"
                                    onPress={() => undefined}
                                >
                                    <IconSearch size={18} />
                                </IconButton>
                            </Row>
                        </Stack>
                    </Surface>
                    <Card testID="plane-card" padding="md">
                        <Stack>
                            <TextField
                                testID="plane-card-field"
                                label="Field on card"
                                value="Card plane"
                                onChangeText={() => undefined}
                            />
                            <Row>
                                <Button testID="plane-card-button" variant="subtle">
                                    Subtle on card
                                </Button>
                                <IconButton
                                    testID="plane-card-icon"
                                    label="Search on card"
                                    variant="subtle"
                                    onPress={() => undefined}
                                >
                                    <IconSearch size={18} />
                                </IconButton>
                            </Row>
                        </Stack>
                    </Card>
                </Stack>
            </Section>

            <Section title="Card">
                <Stack>
                    <Card>
                        <Stack>
                            <AppText variant="labelMd">Static card</AppText>
                            <AppText variant="bodySm" tone="secondary">
                                Recessed card plane with padding and radius tokens.
                            </AppText>
                        </Stack>
                    </Card>
                    <Card
                        onPress={() => setSelectedRow(selectedRow === "maria" ? "ana" : "maria")}
                        accessibilityLabel="Select conversation"
                    >
                        <Row>
                            <AppText variant="labelMd">Pressable card</AppText>
                            <Badge count={2} tone="accent" />
                        </Row>
                    </Card>
                    <Card disabled>
                        <AppText variant="bodySm" tone="muted">
                            Disabled card
                        </AppText>
                    </Card>
                </Stack>
            </Section>

            <Section title="UnderlineTabs">
                <Stack>
                    <UnderlineTabs
                        testID="gallery-tabs"
                        label="Conversation scopes"
                        value={tab}
                        onChange={setTab}
                        tabs={[
                            { id: "queue", label: "Queue" },
                            { id: "mine", label: "Mine" },
                            { id: "all", label: "All" },
                            { id: "closed", label: "Closed", disabled: true },
                        ]}
                    />
                    <AppText variant="bodySm" tone="secondary">
                        Active scope: {tab}
                    </AppText>
                </Stack>
            </Section>

            <Section title="TextField and PasswordField">
                <Stack>
                    <TextField
                        testID="gallery-email"
                        label="E-mail"
                        required
                        hint="Used to sign in"
                        value={email}
                        onChangeText={setEmail}
                        placeholder="name@example.com"
                        keyboardType="email-address"
                        autoCapitalize="none"
                        autoComplete="email"
                    />
                    <TextField
                        testID="gallery-error"
                        label="E-mail"
                        value="not-an-email"
                        onChangeText={() => undefined}
                        error="Enter a valid e-mail"
                    />
                    <TextField
                        testID="gallery-locked"
                        label="Organization"
                        value="Northwind"
                        disabled
                        disabledReason="Managed by the organization"
                        onChangeText={() => undefined}
                    />
                    <PasswordField
                        testID="gallery-password"
                        label="Password"
                        value={password}
                        onChangeText={setPassword}
                        autoCapitalize="none"
                    />
                    <PasswordField
                        testID="gallery-password-error"
                        label="Password"
                        value="abc"
                        onChangeText={() => undefined}
                        error="Type at least 8 characters"
                    />
                </Stack>
            </Section>

            <Section title="ListRow">
                <Stack>
                    <ListRow
                        testID="gallery-row-maria"
                        title="Maria Silva"
                        description="Can I reschedule my appointment?"
                        meta="10:42"
                        leading={<Avatar name="Maria Silva" size={32} />}
                        trailing={<Badge count={2} tone="accent" />}
                        selected={selectedRow === "maria"}
                        onPress={() => setSelectedRow("maria")}
                    />
                    <ListRow
                        testID="gallery-row-ana"
                        title="Ana Souza"
                        description="Thanks, that works for me."
                        meta="09:15"
                        leading={<DepartmentSeal id="a" name="Sales" size={24} />}
                        trailing={<Tag tier="quiet">AI</Tag>}
                        selected={selectedRow === "ana"}
                        onPress={() => setSelectedRow("ana")}
                    />
                    <ListRow
                        testID="gallery-row-disabled"
                        title="Closed conversation"
                        description="Read-only history"
                        meta="Yesterday"
                        disabled
                        onPress={() => undefined}
                    />
                </Stack>
            </Section>

            <Section title="EmptyState">
                <Stack>
                    <EmptyState
                        testID="gallery-empty"
                        title="No conversations yet"
                        description="New arrivals show up here as soon as a channel connects."
                        action={<Button variant="primary">See channels</Button>}
                        secondaryActions={<Button variant="ghost">Refresh</Button>}
                    />
                    <EmptyState
                        testID="gallery-error-state"
                        tone="error"
                        icon={<IconAlertTriangle size={22} color={tokens.popDanger} />}
                        title="Could not load conversations"
                        description="Check the connection and try again."
                        action={<Button variant="primary">Try again</Button>}
                        secondaryActions={<Button variant="ghost">Go back</Button>}
                    />
                </Stack>
            </Section>

            <Section title="Skeleton">
                <Stack>
                    <Skeleton lines={3} height={12} />
                    <Row>
                        <Skeleton width={36} height={36} radius="avatar" />
                        <View style={{ flex: 1, gap: spacing.md }}>
                            <Skeleton width="70%" height={14} />
                            <Skeleton width="45%" height={12} />
                        </View>
                        <Skeleton width={32} height={22} radius="chip" />
                    </Row>
                </Stack>
            </Section>

            <Section title="Toast">
                <Stack>
                    <Toast
                        testID="gallery-toast-info"
                        tone="info"
                        title="New conversation assigned"
                        description="Maria Silva is waiting in the queue."
                        duration={0}
                        onDismiss={() => undefined}
                    />
                    <Toast
                        testID="gallery-toast-success"
                        tone="success"
                        title="Reply sent"
                        description="The customer received your message."
                        duration={0}
                        onDismiss={() => undefined}
                    />
                    <Toast
                        testID="gallery-toast-warn"
                        tone="warn"
                        title="Connection is retrying"
                        description="Messages may arrive late."
                        actionLabel="Retry"
                        onAction={() => undefined}
                        duration={0}
                        onDismiss={() => undefined}
                    />
                    <Toast
                        testID="gallery-toast-danger"
                        tone="danger"
                        title="Could not send"
                        description="The message was not delivered."
                        duration={0}
                        onDismiss={() => undefined}
                    />
                </Stack>
            </Section>

            <Section title="Sheet">
                <Stack>
                    <Button
                        testID="gallery-sheet-open"
                        variant="secondary"
                        onPress={() => setSheetOpen(true)}
                    >
                        Open sheet
                    </Button>
                    <Sheet
                        testID="gallery-sheet"
                        visible={sheetOpen}
                        onClose={() => setSheetOpen(false)}
                        title="Filters"
                        description="Narrow the conversation list"
                        footer={
                            <Row>
                                <Button variant="subtle" onPress={() => setSheetOpen(false)}>
                                    Cancel
                                </Button>
                                <Button variant="primary" onPress={() => setSheetOpen(false)}>
                                    Apply
                                </Button>
                            </Row>
                        }
                    >
                        <Stack>
                            <Row>
                                <Tag tier="default">Channel</Tag>
                                <Tag tone="accent">Unread</Tag>
                            </Row>
                            <AppText variant="bodyMd" tone="secondary">
                                This bottom sheet is a modal dialog with a backdrop, close
                                control and footer actions.
                            </AppText>
                        </Stack>
                    </Sheet>
                </Stack>
            </Section>

            <Section title="Screen">
                <AppText variant="bodyMd" tone="secondary">
                    This gallery runs inside the Screen primitive: main landmark, header,
                    single column and scroll.
                </AppText>
            </Section>
        </Screen>
    );
}

export default function PrimitivesRoute() {
    if (process.env.NODE_ENV === "production") {
        return null;
    }
    return (
        <ThemeProvider>
            <PrimitivesGallery />
        </ThemeProvider>
    );
}

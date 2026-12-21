import { Text, View } from "react-native";
import { prepareMessageSource } from "../src/core/shared";
import { useUiConfig } from "../src/core/uiConfig";

export default function HomeScreen() {
    const config = useUiConfig();
    return (
        <View>
            <Text>{config.product_name}</Text>
            <Text>{prepareMessageSource("POP Harness", "markdown")}</Text>
        </View>
    );
}

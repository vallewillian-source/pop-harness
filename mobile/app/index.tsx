import { Text, View } from "react-native";
import { prepareMessageSource } from "../src/core/shared";

export default function HomeScreen() {
    return (
        <View>
            <Text>POP Harness</Text>
            <Text>{prepareMessageSource("POP Harness", "markdown")}</Text>
        </View>
    );
}

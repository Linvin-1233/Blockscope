import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

import net.minecraft.client.model.geom.LayerDefinitions;
import net.minecraft.client.model.geom.ModelLayerLocation;
import net.minecraft.client.model.geom.ModelLayers;
import net.minecraft.client.model.geom.builders.LayerDefinition;
import net.minecraft.core.registries.BuiltInRegistries;

// Discover the real registry and baked layer definitions in one isolated JVM.
// Geometry serialization reuses the audited local dumper, never game source.
public final class EntityDiscovery {
    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            throw new IllegalArgumentException("usage: EntityDiscovery <output.json>");
        }
        net.minecraft.SharedConstants.setVersion(net.minecraft.DetectedVersion.BUILT_IN);
        net.minecraft.server.Bootstrap.bootStrap();
        var registry = BuiltInRegistries.ENTITY_TYPE;
        List<String> entities = new ArrayList<>();
        for (var type : registry) {
            String id = registry.getKey(type).toString();
            entities.add("{\"id\":" + quote(id)
                + ",\"width\":" + type.getWidth()
                + ",\"height\":" + type.getHeight()
                + ",\"category\":" + quote(type.getCategory().toString()) + "}");
        }
        entities.sort(Comparator.naturalOrder());

        Map<ModelLayerLocation, String> fields = new HashMap<>();
        for (Field field : ModelLayers.class.getFields()) {
            if (Modifier.isStatic(field.getModifiers())
                && field.getType() == ModelLayerLocation.class) {
                fields.put((ModelLayerLocation) field.get(null), field.getName());
            }
        }
        Method dump = ModelDump.class.getDeclaredMethod("dump", LayerDefinition.class);
        dump.setAccessible(true);
        Map<String, String> layers = new TreeMap<>();
        for (var entry : LayerDefinitions.createRoots().entrySet()) {
            String location = entry.getKey().toString();
            String value = "{\"location\":" + quote(location)
                + ",\"field\":" + quote(fields.getOrDefault(entry.getKey(), ""));
            try {
                value += ",\"model\":" + dump.invoke(null, entry.getValue());
            } catch (Exception error) {
                Throwable cause = error.getCause() == null ? error : error.getCause();
                value += ",\"error\":" + quote(cause.toString());
            }
            layers.put(location, value + "}");
        }
        String out = "{\"schemaVersion\":1,\"entities\":["
            + String.join(",", entities) + "],\"layers\":["
            + String.join(",", layers.values()) + "]}\n";
        Files.writeString(Path.of(args[0]), out, StandardCharsets.UTF_8);
    }

    private static String quote(String value) {
        StringBuilder out = new StringBuilder("\"");
        for (char ch : value.toCharArray()) {
            switch (ch) {
                case '\\': out.append("\\\\"); break;
                case '"': out.append("\\\""); break;
                case '\n': out.append("\\n"); break;
                case '\r': out.append("\\r"); break;
                case '\t': out.append("\\t"); break;
                default:
                    if (ch < 32) {
                        out.append(String.format("\\u%04x", (int) ch));
                    } else {
                        out.append(ch);
                    }
            }
        }
        return out.append('"').toString();
    }
}

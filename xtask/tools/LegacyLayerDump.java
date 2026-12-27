package audit;

import com.google.gson.Gson;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

// Explicit locally audited ABIs, not guessed class names or downloaded mappings.
// This reflects builder data only. Renderer state, visibility and attachments are
// deliberately not inferred from a raw layer or counted as visually approved.
public final class LegacyLayerDump {
    private static Object field(Object owner, String name) throws Exception {
        Field field = owner.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field.get(owner);
    }

    private static float number(Object owner, String name) throws Exception {
        return ((Number) field(owner, name)).floatValue();
    }

    private static List<Float> xyz(Object owner) throws Exception {
        return List.of(number(owner, "x"), number(owner, "y"), number(owner, "z"));
    }

    private static Map<String, Object> part(String name, Object definition, boolean scaled)
        throws Exception {
        Map<String, Object> result = new LinkedHashMap<>();
        result.put("name", name);
        Object pose = field(definition, "b");
        String[] keys = {"x", "y", "z", "xRot", "yRot", "zRot"};
        String[] fields = {"b", "c", "d", "e", "f", "g"};
        for (int i = 0; i < keys.length; i++) {
            result.put(keys[i], number(pose, fields[i]));
        }
        result.put("xScale", scaled ? number(pose, "h") : 1.0F);
        result.put("yScale", scaled ? number(pose, "i") : 1.0F);
        result.put("zScale", scaled ? number(pose, "j") : 1.0F);
        List<Object> cubes = new ArrayList<>();
        for (Object cube : (List<?>) field(definition, "a")) {
            Map<String, Object> box = new LinkedHashMap<>();
            box.put("origin", xyz(field(cube, "b")));
            box.put("dimensions", xyz(field(cube, "c")));
            Object grow = field(cube, "d");
            box.put("grow", List.of(number(grow, "b"), number(grow, "c"), number(grow, "d")));
            box.put("mirror", field(cube, "e"));
            Object uv = field(cube, "f"), scale = field(cube, "g");
            box.put("u", number(uv, "a"));
            box.put("v", number(uv, "b"));
            box.put("uScale", number(scale, "a"));
            box.put("vScale", number(scale, "b"));
            box.put("faces", ((java.util.Set<?>) field(cube, "h")).stream()
                .map(Object::toString).sorted().toList());
            cubes.add(box);
        }
        result.put("boxes", cubes);
        Map<String, Object> sorted = new TreeMap<>();
        for (Map.Entry<?, ?> child : ((Map<?, ?>) field(definition, "c")).entrySet()) {
            String childName = (String) child.getKey();
            sorted.put(childName, part(childName, child.getValue(), scaled));
        }
        result.put("children", new ArrayList<>(sorted.values()));
        return result;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 2 || !(args[0].equals("1.20.1")
            || args[0].equals("1.21.10") || args[0].equals("1.21.11"))) {
            throw new IllegalArgumentException("usage: LegacyLayerDump <1.20.1|1.21.10|1.21.11> <output.json>");
        }
        boolean scaled = !args[0].equals("1.20.1");
        boolean autumn = args[0].equals("1.21.10");
        String shared = autumn ? "ac" : scaled ? "w" : "aa";
        String bootstrap = autumn ? "aml" : scaled ? "amv" : "acs";
        String definitions = autumn ? "gyl" : scaled ? "hdd" : "feb";
        String locations = autumn ? "gyn" : scaled ? "hdf" : "fed";
        Class.forName(shared).getMethod("a").invoke(null);
        Class.forName(bootstrap).getMethod("a").invoke(null);
        Map<?, ?> roots = (Map<?, ?>) Class.forName(definitions).getMethod("a").invoke(null);
        Map<Object, List<String>> names = new LinkedHashMap<>();
        for (Field field : Class.forName(locations).getFields()) {
            if (Modifier.isStatic(field.getModifiers()) && !field.getType().isPrimitive()) {
                Object value = field.get(null);
                if (roots.containsKey(value)) {
                    names.computeIfAbsent(value, ignored -> new ArrayList<>()).add(field.getName());
                }
            }
        }
        Map<String, Object> layers = new TreeMap<>();
        for (Map.Entry<?, ?> root : roots.entrySet()) {
            String location = root.getKey().toString();
            List<String> aliases = names.getOrDefault(root.getKey(), List.of()).stream().sorted().toList();
            Map<String, Object> record = new LinkedHashMap<>();
            record.put("location", location);
            record.put("field", aliases.isEmpty() ? "" : aliases.get(0));
            record.put("fields", aliases);
            try {
                Object layer = root.getValue(), material = field(layer, "b");
                Map<String, Object> model = new LinkedHashMap<>();
                model.put("textureWidth", field(material, "a"));
                model.put("textureHeight", field(material, "b"));
                model.put("parts", List.of(part("root", field(field(layer, "a"), "a"), scaled)));
                record.put("model", model);
            } catch (Exception error) {
                record.put("error", error.toString());
            }
            layers.put(location, record);
        }
        Map<String, Object> inventory = new LinkedHashMap<>();
        inventory.put("schemaVersion", 1);
        inventory.put("entityRegistryAvailable", false);
        inventory.put("entities", List.of());
        inventory.put("layers", new ArrayList<>(layers.values()));
        Files.writeString(Path.of(args[1]), new Gson().toJson(inventory) + "\n", StandardCharsets.UTF_8);
    }
}

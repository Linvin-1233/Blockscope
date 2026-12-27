import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.List;
import java.util.Map;

import net.minecraft.client.model.geom.LayerDefinitions;
import net.minecraft.client.model.geom.ModelLayerLocation;
import net.minecraft.client.model.geom.ModelLayers;
import net.minecraft.client.model.geom.ModelPart;
import net.minecraft.client.model.geom.builders.CubeDeformation;
import net.minecraft.client.model.geom.builders.LayerDefinition;
import net.minecraft.client.model.geom.builders.MaterialDefinition;
import net.minecraft.client.model.geom.builders.MeshDefinition;
import net.minecraft.client.model.geom.builders.PartDefinition;
import java.lang.reflect.Constructor;
import java.util.IdentityHashMap;

/**
 * Dump a vanilla model layer as normalized JSON for local review.
 *
 * <p>This tool is intentionally not part of the runtime build. It loads model
 * builder classes from a client jar supplied by the user and reads their
 * private fields; it never writes game code or assets into the repository.</p>
 */
public final class ModelDump {
    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            System.err.println(
                "usage: ModelDump <class> [method] [width] [height] [deformation]");
            System.err.println("       ModelDump layer:<MODEL_LAYERS_FIELD>");
            System.err.println("       ModelDump baby:<CLASS>:<MODEL_LAYERS_FIELD>");
            System.exit(2);
        }

        if (args[0].startsWith("layer:")) {
            System.out.println(dumpLayer(args[0].substring("layer:".length())));
            return;
        }

        if (args[0].startsWith("baby:")) {
            String[] parts = args[0].split(":");
            if (parts.length != 3) {
                throw new IllegalArgumentException(
                    "baby mode requires baby:<class>:<MODEL_LAYERS_FIELD>");
            }
            System.out.println(dumpBabySpec(parts[1], parts[2]));
            return;
        }

        Class<?> type = Class.forName(args[0]);
        String methodName = args.length > 1 ? args[1] : "createBodyLayer";
        int width = args.length > 2 ? Integer.parseInt(args[2]) : 64;
        int height = args.length > 3 ? Integer.parseInt(args[3]) : 64;
        float deformation = args.length > 4 ? Float.parseFloat(args[4]) : 0.0F;

        Method candidate = findMethod(type, methodName);
        if (candidate == null) {
            System.err.println("no supported " + methodName + " on " + type.getName());
            System.exit(3);
        }

        Object result = candidate.invoke(null, arguments(candidate, deformation));
        LayerDefinition layer;
        if (result instanceof LayerDefinition definition) {
            layer = definition;
        } else if (result instanceof MeshDefinition mesh) {
            layer = LayerDefinition.create(mesh, width, height);
        } else {
            System.err.println("unsupported return type " + result.getClass().getName());
            System.exit(4);
            return;
        }

        System.out.println(dump(layer));
    }

    private static Method findMethod(Class<?> type, String name) {
        for (Method method : type.getMethods()) {
            if (!method.getName().equals(name)) {
                continue;
            }
            if (!LayerDefinition.class.isAssignableFrom(method.getReturnType())
                && !MeshDefinition.class.isAssignableFrom(method.getReturnType())) {
                continue;
            }
            boolean supported = true;
            for (Class<?> parameter : method.getParameterTypes()) {
                if (parameter != CubeDeformation.class
                    && parameter != float.class
                    && parameter != int.class
                    && parameter != boolean.class) {
                    supported = false;
                }
            }
            if (supported) {
                return method;
            }
        }
        return null;
    }

    private static Object[] arguments(Method method, float deformation) {
        Class<?>[] types = method.getParameterTypes();
        Object[] values = new Object[types.length];
        CubeDeformation grow = new CubeDeformation(deformation);
        for (int index = 0; index < types.length; index++) {
            Class<?> parameter = types[index];
            if (parameter == CubeDeformation.class) {
                values[index] = grow;
            } else if (parameter == float.class) {
                values[index] = 0.0F;
            } else if (parameter == int.class) {
                values[index] = 0;
            } else if (parameter == boolean.class) {
                values[index] = false;
            }
        }
        return values;
    }

    private static String dumpLayer(String layerName) throws Exception {
        net.minecraft.SharedConstants.setVersion(net.minecraft.DetectedVersion.BUILT_IN);
        net.minecraft.server.Bootstrap.bootStrap();
        Field field = ModelLayers.class.getField(layerName);
        ModelLayerLocation location = (ModelLayerLocation) field.get(null);
        Map<ModelLayerLocation, LayerDefinition> roots = LayerDefinitions.createRoots();
        LayerDefinition layer = roots.get(location);
        if (layer == null) {
            throw new IllegalArgumentException(
                "no baked layer definition for " + location + " (" + layerName + ")");
        }
        return dump(layer);
    }

    /**
     * Describe which groups a 1.20.1 model scales for babies and by how much.
     *
     * <p>Baby transforms live in the model class, not in the baked layer, so the
     * Rust side cannot infer them from a layer dump. This mode reflects the real
     * model instance and reports the group paths plus the exact parameters. It
     * never writes game code or assets.</p>
     */
    private static String dumpBabySpec(String className, String layerName) throws Exception {
        net.minecraft.SharedConstants.setVersion(net.minecraft.DetectedVersion.BUILT_IN);
        net.minecraft.server.Bootstrap.bootStrap();
        Field field = ModelLayers.class.getField(layerName);
        ModelLayerLocation location = (ModelLayerLocation) field.get(null);
        LayerDefinition layer = LayerDefinitions.createRoots().get(location);
        if (layer == null) {
            throw new IllegalArgumentException("no baked layer definition for " + layerName);
        }
        ModelPart baked = layer.bakeRoot();
        Class<?> type = Class.forName(className);
        Constructor<?> constructor = type.getDeclaredConstructor(ModelPart.class);
        constructor.setAccessible(true);
        Object model = constructor.newInstance(baked);

        Map<ModelPart, String> paths = new IdentityHashMap<>();
        collectPartPaths(baked, "", paths);

        StringBuilder out = new StringBuilder();
        Class<?> ageableClass = optionalClass("net.minecraft.client.model.AgeableListModel");
        if (ageableClass != null && ageableClass.isInstance(model)) {
            out.append("{\"kind\":\"ageable\"");
            out.append(",\"scaleHead\":").append(read(ageableClass, model, "scaleHead"));
            out.append(",\"babyYHeadOffset\":")
                .append(read(ageableClass, model, "babyYHeadOffset"));
            out.append(",\"babyZHeadOffset\":")
                .append(read(ageableClass, model, "babyZHeadOffset"));
            out.append(",\"babyHeadScale\":")
                .append(read(ageableClass, model, "babyHeadScale"));
            out.append(",\"babyBodyScale\":")
                .append(read(ageableClass, model, "babyBodyScale"));
            out.append(",\"bodyYOffset\":")
                .append(read(ageableClass, model, "bodyYOffset"));
            appendPaths(out, "head", invokeParts(ageableClass, model, "headParts"), paths);
            appendPaths(out, "body", invokeParts(ageableClass, model, "bodyParts"), paths);
            out.append('}');
            return out.toString();
        }
        Class<?> hierarchicalClass =
            optionalClass("net.minecraft.client.model.AgeableHierarchicalModel");
        if (hierarchicalClass != null && hierarchicalClass.isInstance(model)) {
            out.append("{\"kind\":\"ageableHierarchical\"");
            out.append(",\"youngScaleFactor\":")
                .append(read(hierarchicalClass, model, "youngScaleFactor"));
            out.append(",\"bodyYOffset\":")
                .append(read(hierarchicalClass, model, "bodyYOffset"));
            out.append(",\"root\":[");
            @SuppressWarnings("unchecked")
            Map<String, ModelPart> children =
                (Map<String, ModelPart>) read(ModelPart.class, baked, "children");
            boolean first = true;
            for (String name : children.keySet()) {
                if (!first) {
                    out.append(',');
                }
                first = false;
                out.append(quote(name));
            }
            out.append("]}");
            return out.toString();
        }
        throw new IllegalArgumentException(
            "baby mode supports AgeableListModel and AgeableHierarchicalModel, not "
                + type.getName());
    }

    private static Class<?> optionalClass(String name) {
        try {
            return Class.forName(name);
        } catch (ClassNotFoundException ignored) {
            return null;
        }
    }

    private static void collectPartPaths(
        ModelPart part, String prefix, Map<ModelPart, String> out) throws Exception {
        @SuppressWarnings("unchecked")
        Map<String, ModelPart> children =
            (Map<String, ModelPart>) read(ModelPart.class, part, "children");
        for (Map.Entry<String, ModelPart> entry : children.entrySet()) {
            String path = prefix.isEmpty() ? entry.getKey() : prefix + "/" + entry.getKey();
            out.put(entry.getValue(), path);
            collectPartPaths(entry.getValue(), path, out);
        }
    }

    private static void appendPaths(
        StringBuilder out, String key, Iterable<ModelPart> parts, Map<ModelPart, String> paths) {
        out.append(",\"").append(key).append("\":[");
        boolean first = true;
        for (ModelPart part : parts) {
            String path = paths.get(part);
            if (path == null) {
                throw new IllegalStateException("baby group part is not in the baked root");
            }
            if (!first) {
                out.append(',');
            }
            first = false;
            out.append(quote(path));
        }
        out.append(']');
    }

    @SuppressWarnings("unchecked")
    private static Iterable<ModelPart> invokeParts(
        Class<?> owner, Object model, String name) throws Exception {
        Method method = owner.getDeclaredMethod(name);
        method.setAccessible(true);
        return (Iterable<ModelPart>) method.invoke(model);
    }

    private static String dump(LayerDefinition layer) throws Exception {
        MeshDefinition mesh = (MeshDefinition) read(LayerDefinition.class, layer, "mesh");
        MaterialDefinition material =
            (MaterialDefinition) read(LayerDefinition.class, layer, "material");
        int width = ((Number) read(MaterialDefinition.class, material, "xTexSize")).intValue();
        int height = ((Number) read(MaterialDefinition.class, material, "yTexSize")).intValue();

        StringBuilder out = new StringBuilder();
        out.append("{\"textureWidth\":").append(width);
        out.append(",\"textureHeight\":").append(height);
        out.append(",\"parts\":[");
        dumpPart(mesh.getRoot(), "root", out);
        out.append("]}");
        return out.toString();
    }

    private static void dumpPart(PartDefinition part, String name, StringBuilder out)
        throws Exception {
        Object pose = read(PartDefinition.class, part, "partPose");
        out.append("{\"name\":").append(quote(name));
        appendFloat(out, "x", pose, "x");
        appendFloat(out, "y", pose, "y");
        appendFloat(out, "z", pose, "z");
        appendFloat(out, "xRot", pose, "xRot");
        appendFloat(out, "yRot", pose, "yRot");
        appendFloat(out, "zRot", pose, "zRot");
        appendFloatOrDefault(out, "xScale", pose, "xScale", 1.0);
        appendFloatOrDefault(out, "yScale", pose, "yScale", 1.0);
        appendFloatOrDefault(out, "zScale", pose, "zScale", 1.0);

        @SuppressWarnings("unchecked")
        List<Object> cubes = (List<Object>) read(PartDefinition.class, part, "cubes");
        out.append(",\"boxes\":[");
        for (int index = 0; index < cubes.size(); index++) {
            if (index > 0) {
                out.append(',');
            }
            dumpCube(cubes.get(index), out);
        }
        out.append(']');

        @SuppressWarnings("unchecked")
        Map<String, PartDefinition> children =
            (Map<String, PartDefinition>) read(PartDefinition.class, part, "children");
        out.append(",\"children\":[");
        boolean first = true;
        for (Map.Entry<String, PartDefinition> entry : children.entrySet()) {
            if (!first) {
                out.append(',');
            }
            first = false;
            dumpPart(entry.getValue(), entry.getKey(), out);
        }
        out.append("]}");
    }

    private static void dumpCube(Object cube, StringBuilder out) throws Exception {
        Class<?> type = cube.getClass();
        Object origin = read(type, cube, "origin");
        Object dimensions = read(type, cube, "dimensions");
        Object grow = read(type, cube, "grow");
        Object texCoord = read(type, cube, "texCoord");
        Object texScale = read(type, cube, "texScale");
        boolean mirror = (Boolean) read(type, cube, "mirror");

        out.append("{\"origin\":[")
            .append(number(origin, "x"))
            .append(',')
            .append(number(origin, "y"))
            .append(',')
            .append(number(origin, "z"))
            .append("],\"dimensions\":[")
            .append(number(dimensions, "x"))
            .append(',')
            .append(number(dimensions, "y"))
            .append(',')
            .append(number(dimensions, "z"))
            .append("],\"grow\":[")
            .append(number(grow, "growX"))
            .append(',')
            .append(number(grow, "growY"))
            .append(',')
            .append(number(grow, "growZ"))
            .append("],\"mirror\":")
            .append(mirror)
            .append(",\"u\":")
            .append(number(texCoord, "u"))
            .append(",\"v\":")
            .append(number(texCoord, "v"))
            .append(",\"uScale\":")
            .append(number(texScale, "u"))
            .append(",\"vScale\":")
            .append(number(texScale, "v"));
        @SuppressWarnings("unchecked")
        java.util.Set<Object> faces =
            (java.util.Set<Object>) read(type, cube, "visibleFaces");
        out.append(",\"faces\":[");
        boolean first = true;
        for (String face : faces.stream().map(Object::toString).sorted().toList()) {
            if (!first) {
                out.append(',');
            }
            first = false;
            out.append(quote(face));
        }
        out.append("]}");
    }

    private static Object read(Class<?> type, Object instance, String name) throws Exception {
        Field field = type.getDeclaredField(name);
        field.setAccessible(true);
        return field.get(instance);
    }

    private static void appendFloat(
        StringBuilder out, String key, Object instance, String fieldName) throws Exception {
        out.append(",\"").append(key).append("\":").append(number(instance, fieldName));
    }

    private static void appendFloatOrDefault(
        StringBuilder out, String key, Object instance, String fieldName, double fallback)
        throws Exception {
        String value;
        try {
            value = number(instance, fieldName);
        } catch (NoSuchFieldException ignored) {
            value = Double.toString(fallback);
        }
        out.append(",\"").append(key).append("\":").append(value);
    }

    private static String number(Object instance, String name) throws Exception {
        try {
            Method method = instance.getClass().getMethod(name);
            return method.invoke(instance).toString();
        } catch (NoSuchMethodException ignored) {
            return read(instance.getClass(), instance, name).toString();
        }
    }

    private static String quote(String value) {
        return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
